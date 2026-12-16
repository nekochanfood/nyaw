//! D-Bus の監視接続（`BecomeMonitor`）。通知に関するメッセージだけを受信し、[`Event`] にして送出する。
//! 監視接続はメッセージを送信できないため、呼び出しには別の接続を使う。

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver};
use std::thread;

use zbus::MatchRule;
use zbus::blocking::{Connection, MessageIterator, connection::Builder, fdo::MonitoringProxy};
use zbus::message::{Flags, Message, Type};
use zbus::zvariant::Value;

use super::parse::{self, NotifyArgs};
use super::store::{Event, Origin, Post};
use super::{FDO, GTK};

/// ポータルが通知の実装を呼び出すインターフェース。
const PORTAL: &str = "org.freedesktop.impl.portal.Notification";
/// 受信待ちのメッセージの上限。
const QUEUE: usize = 1024;

/// 監視する対象。応答は、通知を受け付けるサーバーが送るものに限る。
const RULES: [&str; 8] = [
    "type='method_call',interface='org.freedesktop.Notifications',member='Notify'",
    "type='signal',interface='org.freedesktop.Notifications',member='NotificationClosed'",
    "type='method_call',interface='org.gtk.Notifications'",
    "type='method_call',interface='org.freedesktop.impl.portal.Notification'",
    "type='method_return',sender='org.freedesktop.Notifications'",
    "type='error',sender='org.freedesktop.Notifications'",
    "type='method_return',sender='org.gtk.Notifications'",
    "type='error',sender='org.gtk.Notifications'",
];

/// `builder` の接続を監視接続にし、受信用のスレッドを起動する。返した接続を閉じるとスレッドは終了する。
pub(super) fn start(builder: Builder<'_>) -> zbus::Result<(Connection, Receiver<Event>)> {
    let connection = builder.max_queued(QUEUE).build()?;
    // 監視の開始直後のメッセージを取りこぼさないよう、受信を先に準備する。
    let messages = MessageIterator::from(&connection);
    let rules = RULES
        .iter()
        .map(|r| MatchRule::try_from(*r))
        .collect::<Result<Vec<_>, _>>()?;
    MonitoringProxy::new(&connection)?.become_monitor(&rules, 0)?;
    let (sender, events) = mpsc::channel();
    thread::Builder::new()
        .name("notification-monitor".into())
        .spawn(move || {
            for message in messages {
                let Ok(message) = message else { break };
                if let Some(event) = event(&message)
                    && sender.send(event).is_err()
                {
                    break;
                }
            }
            logger::debug!("notification monitor stopped");
        })
        .map_err(|e| zbus::Error::Failure(e.to_string()))?;
    Ok((connection, events))
}

/// 通知に関係するメッセージを出来事にする。形式の合わないメッセージは無視する。
fn event(message: &Message) -> Option<Event> {
    let header = message.header();
    let sender = header.sender()?.to_string();
    let destination = || header.destination().map(|d| d.to_string());
    let body = message.body();
    match header.message_type() {
        Type::MethodReturn => Some(Event::Reply {
            caller: destination()?,
            serial: header.reply_serial()?.get(),
            server: sender,
            id: body.deserialize::<u32>().ok(),
        }),
        Type::Error => Some(Event::Failed {
            caller: destination()?,
            serial: header.reply_serial()?.get(),
        }),
        Type::Signal => {
            let interface = header.interface()?.as_str();
            if interface != FDO || header.member()?.as_str() != "NotificationClosed" {
                return None;
            }
            let (id, reason) = body.deserialize::<(u32, u32)>().ok()?;
            Some(Event::Closed {
                server: sender,
                id,
                reason,
            })
        }
        Type::MethodCall => {
            let primary = message.primary_header();
            let serial = (!primary.flags().contains(Flags::NoReplyExpected))
                .then(|| primary.serial_num().get());
            let post = match (header.interface()?.as_str(), header.member()?.as_str()) {
                (FDO, "Notify") => {
                    let args: NotifyArgs<'_> = body.deserialize().ok()?;
                    // GNOME は通知を内部で転送する。転送した呼び出しは、このヒントで除外する。
                    if args.6.contains_key("x-shell-sender") {
                        return None;
                    }
                    let (content, replaces) = parse::notify(args);
                    Post {
                        origin: Origin::Fdo { replaces },
                        content,
                    }
                }
                (interface @ (GTK | PORTAL), "AddNotification") => {
                    let (app, id, dict) = body
                        .deserialize::<(&str, &str, HashMap<&str, Value<'_>>)>()
                        .ok()?;
                    let content = parse::application(app, &dict);
                    let (app, id) = (app.to_owned(), id.to_owned());
                    let origin = if interface == GTK {
                        Origin::Gtk { app, id }
                    } else {
                        Origin::Portal {
                            app,
                            id,
                            destination: destination()?,
                        }
                    };
                    Post { origin, content }
                }
                (GTK | PORTAL, "RemoveNotification") => {
                    let (app, id) = body.deserialize::<(String, String)>().ok()?;
                    return Some(Event::Withdraw { app, id });
                }
                _ => return None,
            };
            Some(Event::Post {
                sender,
                serial,
                post: Box::new(post),
            })
        }
    }
}

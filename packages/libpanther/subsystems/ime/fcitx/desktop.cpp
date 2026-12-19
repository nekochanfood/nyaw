// 利用者のデスクトップの fcitx5 に読み込ませるアドオン。このアプリが変換した文字列を、フォーカスのある入力欄に出す。
//
// 変換はしない。アプリから受け取った変換中の文字列を入力欄に下線付きで出し、確定した文字列を入れるだけである。候補は
// 受け取らない（アプリのキーボードに出る）。利用者が選んでいる入力メソッドは切り替えないので、物理キーボードの入力は
// 変わらず、アプリが落ちても、使えない入力メソッドが選ばれたまま残ることはない。
//
// fcitx5 の D-Bus の接続に、パス `/panther/desktop`、インターフェース `panther.Desktop2` で次を公開する。
//
// - `Preedit(a(sb) segments, i cursor) -> b`: 変換中の文字列を出す。`segments` は文節の字と、変換の対象かどうか。`cursor` は
//   バイト単位の位置で、負なら出さない。空の `segments` は、出していた文字列を消す。
// - `Commit(s text, t field) -> b`: 出していた文字列を消し、`text` を確定した文字列として入れる。`field` は入れる先の
//   入力欄の番号で、今の入力欄と違えば入れない（確定するまでにフォーカスが別の入力欄へ移ったとき）。
// - `State() -> (bbt)`: 文字を入れられる入力欄があるか、伏せる欄（パスワードなど）か、その入力欄の番号。番号は、入力欄が
//   フォーカスを得るたびに新しくなる。
// - シグナル `Changed(bbt)`: `State` の中身が変わった。
// - シグナル `Cancelled()`: 出していた文字列を、アプリの依頼によらず消した（物理キーボードで打った、入力欄がリセットされた）。
//   入力欄を離れたときも出していた文字列は消すが、知らせるのは `Changed` だけにする（アプリは変換を続け、次の入力欄に出し直す）。
//
// 返り値の `b` は、入れる先の入力欄があったか（利用者の入力メソッドが変換中の文字列を出している欄には出さない）。伏せる欄には `Preedit` を出さない。
//
// インターフェースを変えたら、名前の番号を上げる。fcitx5 は読み込んだ古いアドオンを再起動するまで使い続けるので、
// アプリが古いアドオンと話さないようにする。

#include <fcitx-module/dbus/dbus_public.h>
#include <fcitx-utils/capabilityflags.h>
#include <fcitx-utils/dbus/bus.h>
#include <fcitx-utils/dbus/message.h>
#include <fcitx-utils/dbus/objectvtable.h>
#include <fcitx-utils/dbus/servicewatcher.h>
#include <fcitx-utils/textformatflags.h>
#include <fcitx/addonfactory.h>
#include <fcitx/addoninstance.h>
#include <fcitx/addonmanager.h>
#include <fcitx/event.h>
#include <fcitx/inputcontext.h>
#include <fcitx/inputpanel.h>
#include <fcitx/instance.h>
#include <fcitx/text.h>

#include <chrono>
#include <cstdint>
#include <memory>
#include <string>
#include <tuple>
#include <vector>

namespace {

using Segment = fcitx::dbus::DBusStruct<std::string, bool>;
/// 入力欄があるか、伏せる欄か、入力欄の番号。
using Field = std::tuple<bool, bool, uint64_t>;

class Desktop final : public fcitx::AddonInstance, public fcitx::dbus::ObjectVTable<Desktop> {
public:
    explicit Desktop(fcitx::Instance *instance) : instance_(instance) {
        auto *dbus = instance->addonManager().addon("dbus", true);
        if (!dbus) {
            return;
        }
        auto *bus = dbus->call<fcitx::IDBusModule::bus>();
        services_ = std::make_unique<fcitx::dbus::ServiceWatcher>(*bus);
        bus->addObjectVTable("/panther/desktop", "panther.Desktop2", *this);
        using fcitx::EventType;
        using fcitx::EventWatcherPhase;
        // 物理キーボードで打ったら、利用者の入力メソッドが処理する前に、出していた文字列を消す。
        watch(EventType::InputContextKeyEvent, EventWatcherPhase::PreInputMethod,
              [this](fcitx::Event &event) {
                  auto &key = static_cast<fcitx::KeyEvent &>(event);
                  if (!key.isRelease() && key.inputContext() == shown_.get()) {
                      cancel();
                  }
              });
        watch(EventType::InputContextFocusOut, EventWatcherPhase::PreInputMethod,
              [this](fcitx::Event &event) {
                  auto *ic = static_cast<fcitx::InputContextEvent &>(event).inputContext();
                  // ウィンドウを切り替える間に入力欄が一時的に無くなっても、アプリは変換を続ける。文字列は離れた欄から消す。
                  if (ic == shown_.get()) {
                      clear();
                  }
                  // この時点では、まだフォーカスが残って見える。
                  notify(ic);
              });
        watch(EventType::InputContextReset, EventWatcherPhase::PreInputMethod,
              [this](fcitx::Event &event) {
                  if (static_cast<fcitx::InputContextEvent &>(event).inputContext() ==
                      shown_.get()) {
                      cancel();
                  }
              });
        // フォーカスを得るたびに、入力欄に新しい番号を付ける（同じウィンドウの中で入力欄を移っても、同じ InputContext の
        // ことがある）。確定は、頼んだときの番号の入力欄にだけ入れる。
        watch(EventType::InputContextFocusIn, EventWatcherPhase::PostInputMethod,
              [this](fcitx::Event &event) {
                  numbered_ = static_cast<fcitx::InputContextEvent &>(event).inputContext()->watch();
                  number_ = ++numbers_;
                  notify(nullptr);
              });
        // 出している欄が伏せる欄になったら、出していた文字列を消す。
        watch(EventType::InputContextCapabilityChanged, EventWatcherPhase::PostInputMethod,
              [this](fcitx::Event &event) {
                  auto *ic = static_cast<fcitx::InputContextEvent &>(event).inputContext();
                  if (ic == shown_.get() && secret(ic)) {
                      clear();
                  }
                  notify(nullptr);
              });
    }

private:
    /// 文字を入れる先の入力欄。
    fcitx::InputContext *focused() {
        auto *ic = instance_->lastFocusedInputContext();
        return ic && ic->hasFocus() ? ic : nullptr;
    }

    static bool secret(fcitx::InputContext *ic) {
        return ic->capabilityFlags().testAny(
            fcitx::CapabilityFlags{fcitx::CapabilityFlag::Password, fcitx::CapabilityFlag::Sensitive});
    }

    /// 今の入力欄。`leaving` は、フォーカスを失う途中の入力欄。
    Field field(fcitx::InputContext *leaving) {
        auto *ic = focused();
        if (!ic || ic == leaving) {
            return {false, false, 0};
        }
        return {true, secret(ic), number(ic)};
    }

    /// 入力欄の番号。フォーカスを得るたびに新しくする（アドオンを読み込む前からフォーカスのある欄には、初めて尋ねたときに付ける）。
    uint64_t number(fcitx::InputContext *ic) {
        if (numbered_.get() != ic) {
            numbered_ = ic->watch();
            number_ = ++numbers_;
        }
        return number_;
    }

    void notify(fcitx::InputContext *leaving) {
        auto now = field(leaving);
        if (now != reported_) {
            reported_ = now;
            changed(std::get<0>(now), std::get<1>(now), std::get<2>(now));
        }
    }

    /// 出していた文字列を消す。
    void clear() {
        if (auto *ic = shown_.get()) {
            show(ic, fcitx::Text());
        }
        shown_.unwatch();
        owner_.reset();
    }

    void cancel() {
        clear();
        cancelled();
    }

    static void show(fcitx::InputContext *ic, const fcitx::Text &text) {
        ic->inputPanel().setClientPreedit(text);
        ic->updatePreedit();
    }

    bool preedit(const std::vector<Segment> &segments, int32_t cursor) {
        auto *ic = focused();
        if (!ic || secret(ic)) {
            clear();
            return false;
        }
        if (shown_.get() != ic) {
            clear();
            // 利用者の入力メソッドが変換中の文字列を出していれば、上書きしない（消すと元に戻せない）。
            if (!ic->inputPanel().clientPreedit().toString().empty()) {
                return false;
            }
        }
        fcitx::Text text;
        for (const auto &segment : segments) {
            // DontCommit が無いと、入力欄を離れたときに fcitx5 が確定してしまう。
            fcitx::TextFormatFlags format{fcitx::TextFormatFlag::Underline,
                                          fcitx::TextFormatFlag::DontCommit};
            if (std::get<1>(segment)) {
                format |= fcitx::TextFormatFlag::HighLight;
            }
            text.append(std::get<0>(segment), format);
        }
        if (text.empty()) {
            clear();
            return true;
        }
        text.setCursor(cursor);
        shown_ = ic->watch();
        show(ic, text);
        // アプリが落ちたら、出していた文字列を消す。
        auto sender = currentMessage()->sender();
        owner_ = services_->watchService(
            sender, [this](const std::string &, const std::string &, const std::string &now) {
                if (now.empty()) {
                    clear();
                }
            });
        return true;
    }

    bool commit(const std::string &text, uint64_t field) {
        auto *ic = focused();
        clear();
        // 頼んだ後にフォーカスが移った入力欄には入れない。
        if (!ic || number(ic) != field) {
            return false;
        }
        ic->commitString(text);
        return true;
    }

    /// 今の入力欄を返し、`Changed` でも知らせる。返事とシグナルの順は決まらないので、アプリはシグナルの方を使う。
    Field state() {
        reported_ = field(nullptr);
        changed(std::get<0>(reported_), std::get<1>(reported_), std::get<2>(reported_));
        return reported_;
    }

    template <typename F>
    void watch(fcitx::EventType type, fcitx::EventWatcherPhase phase, F handler) {
        watchers_.emplace_back(instance_->watchEvent(type, phase, std::move(handler)));
    }

    FCITX_OBJECT_VTABLE_METHOD(preedit, "Preedit", "a(sb)i", "b");
    FCITX_OBJECT_VTABLE_METHOD(commit, "Commit", "st", "b");
    FCITX_OBJECT_VTABLE_METHOD(state, "State", "", "bbt");
    FCITX_OBJECT_VTABLE_SIGNAL(changed, "Changed", "bbt");
    FCITX_OBJECT_VTABLE_SIGNAL(cancelled, "Cancelled", "");

    fcitx::Instance *instance_;
    std::unique_ptr<fcitx::dbus::ServiceWatcher> services_;
    /// 変換中の文字列を出している入力欄と、出すよう頼んだアプリの監視。
    fcitx::TrackableObjectReference<fcitx::InputContext> shown_;
    std::unique_ptr<fcitx::HandlerTableEntry<fcitx::dbus::ServiceWatcherCallback>> owner_;
    Field reported_{false, false, 0};
    /// 番号を付けた入力欄と、その番号。
    fcitx::TrackableObjectReference<fcitx::InputContext> numbered_;
    uint64_t number_ = 0;
    // fcitx5 を起動し直すと、番号は別の値から始まる（前の fcitx5 宛ての確定を、新しい入力欄に入れない）。
    uint64_t numbers_ = static_cast<uint64_t>(std::chrono::system_clock::now().time_since_epoch().count());
    std::vector<std::unique_ptr<fcitx::HandlerTableEntry<fcitx::EventHandler>>> watchers_;
};

class Factory : public fcitx::AddonFactory {
    fcitx::AddonInstance *create(fcitx::AddonManager *manager) override {
        return new Desktop(manager->instance());
    }
};

} // namespace

FCITX_ADDON_FACTORY(Factory)

//! 画面から利用するアプリの起動と終了の入口。
use std::rc::Rc;

use gpui::App;
use kernel::desktop::{self, EmbeddedApp, Error};

/// 内部アプリの操作。テストや別の起動構成では実装を差し替えられる。
pub trait Applications: 'static {
    fn launch(&self, id: &str) -> Result<(), Error>;
    fn running(&self) -> Vec<EmbeddedApp>;
    fn close(&self, id: &str);
    fn terminate(&self, id: &str, force: bool);
}

struct SystemApplications;
impl Applications for SystemApplications {
    fn launch(&self, id: &str) -> Result<(), Error> {
        desktop::launch(id)
    }
    fn running(&self) -> Vec<EmbeddedApp> {
        desktop::embedded_apps()
    }
    fn close(&self, id: &str) {
        desktop::close_embedded_app(id)
    }
    fn terminate(&self, id: &str, force: bool) {
        desktop::terminate_embedded_app(id, force)
    }
}

struct Service(Rc<dyn Applications>);
impl gpui::Global for Service {}

/// アプリの操作先を指定する。指定しなければ OS の実装を使う。
pub fn install(service: impl Applications, cx: &mut App) {
    cx.set_global(Service(Rc::new(service)));
}

fn service(cx: &App) -> &dyn Applications {
    static SYSTEM: SystemApplications = SystemApplications;
    cx.try_global::<Service>()
        .map(|s| s.0.as_ref())
        .unwrap_or(&SYSTEM)
}

pub fn launch(id: &str, cx: &App) -> Result<(), Error> {
    service(cx).launch(id)
}
pub fn running(cx: &App) -> Vec<EmbeddedApp> {
    service(cx).running()
}
pub fn close(id: &str, cx: &App) {
    service(cx).close(id)
}
pub fn terminate(id: &str, force: bool, cx: &App) {
    service(cx).terminate(id, force)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use std::cell::RefCell;

    struct Fake(Rc<RefCell<Vec<String>>>);
    impl Applications for Fake {
        fn launch(&self, id: &str) -> Result<(), Error> {
            self.0.borrow_mut().push(format!("launch:{id}"));
            Ok(())
        }
        fn running(&self) -> Vec<EmbeddedApp> {
            Vec::new()
        }
        fn close(&self, id: &str) {
            self.0.borrow_mut().push(format!("close:{id}"));
        }
        fn terminate(&self, id: &str, force: bool) {
            self.0.borrow_mut().push(format!("terminate:{id}:{force}"));
        }
    }

    #[gpui::test]
    fn operations_use_the_installed_service(cx: &mut TestAppContext) {
        let calls = Rc::new(RefCell::new(Vec::new()));
        cx.update(|cx| {
            install(Fake(calls.clone()), cx);
            launch("editor", cx).unwrap();
            assert!(running(cx).is_empty());
            close("editor", cx);
            terminate("editor", true, cx);
        });
        assert_eq!(
            *calls.borrow(),
            ["launch:editor", "close:editor", "terminate:editor:true"]
        );
    }
}

use super::*;
use design::icons;

const STEPS: usize = 4;

/// ウィザードのテスト画面: ようこそ → ステップ 1 → ステップ 2 → 完了。`wizard-next` / `wizard-back` / `wizard-restart`。
/// 画面は `navigation` のスタック（右からスライドイン。長押し状態で右から左へ移動するとスワイプバック）。
pub struct WizardTest {
    pub wizard: components::Wizard,
}

impl WizardTest {
    pub fn new(_panel: PanelId) -> Self {
        Self {
            wizard: components::Wizard::new(STEPS),
        }
    }
}

/// `from` の隣にウィザードを開く（サイズはオーバーレイの既定値。4:3）。
pub fn spawn(from: PanelId) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |_, _, cx| {
        cx.default_global::<PanelControl>().spawns.push(
            PanelSpec::spawn(from, |id, _, _| WizardTest::new(id)).titled("testing.open.wizard"),
        )
    }
}

impl Render for WizardTest {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let this = cx.entity();
        let stack: Vec<usize> = (0..=self.wizard.step()).collect();
        let page = {
            let this = this.clone();
            move |&step: &usize, _: &mut Window, cx: &mut App| {
                let go = |forward: bool| {
                    let this = this.clone();
                    move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                        this.update(cx, |v, cx| {
                            if forward {
                                v.wizard.next()
                            } else {
                                v.wizard.back()
                            };
                            cx.notify();
                        })
                    }
                };
                if step == 0 {
                    let next = components::wizard_next(
                        &theme,
                        "wizard-next",
                        i18n::t(cx, "testing.wizard.start"),
                    )
                    .on_click(go(true));
                    return components::wizard_welcome(
                        &theme,
                        "wizard",
                        components::wizard_icon(&theme, &icons::STAR),
                        i18n::t(cx, "testing.wizard.welcome_title"),
                        i18n::t(cx, "testing.wizard.welcome_description"),
                        None::<components::Button>,
                        next,
                    )
                    .into_any_element();
                }
                if step == STEPS - 1 {
                    let this = this.clone();
                    let again = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                        this.update(cx, |v, cx| {
                            v.wizard = components::Wizard::new(STEPS);
                            cx.notify();
                        })
                    };
                    let b = components::wizard_next(
                        &theme,
                        "wizard-restart",
                        i18n::t(cx, "testing.wizard.restart"),
                    )
                    .on_click(again);
                    return components::wizard_welcome(
                        &theme,
                        "wizard",
                        components::wizard_icon(&theme, &icons::CHECK_CIRCLE),
                        i18n::t(cx, "testing.wizard.done_title"),
                        i18n::t(cx, "testing.wizard.done_description"),
                        None::<components::Button>,
                        b,
                    )
                    .into_any_element();
                }
                let form = div()
                    .id("wizard-form")
                    .debug_selector(|| "wizard-form".into())
                    .p(px(spacing::XL))
                    .rounded(px(radius::LG))
                    .bg(rgba(theme.card))
                    .child(i18n::t(cx, "testing.wizard.form"));
                components::wizard_step(
                    &theme,
                    "wizard",
                    components::wizard_icon(&theme, &icons::STAR),
                    i18n::tf(cx, "testing.wizard.step_title", &[("n", &step.to_string())]),
                    i18n::t(cx, "testing.wizard.step_description"),
                    form,
                    Some(
                        components::wizard_back(
                            &theme,
                            "wizard-back",
                            i18n::t(cx, "testing.wizard.back"),
                        )
                        .on_click(go(false)),
                    ),
                    components::wizard_next(
                        &theme,
                        "wizard-next",
                        i18n::t(cx, "testing.wizard.next"),
                    )
                    .on_click(go(true)),
                )
                .into_any_element()
            }
        };
        let swipe_back = move |_: &mut Window, cx: &mut App| {
            this.update(cx, |v, cx| {
                v.wizard.back();
                cx.notify();
            })
        };
        components::wizard_panel(&theme).child(components::navigation(
            &theme,
            "wizard-nav",
            &stack,
            page,
            swipe_back,
        ))
    }
}

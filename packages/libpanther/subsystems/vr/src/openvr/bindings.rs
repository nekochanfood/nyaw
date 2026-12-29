//! SteamVR の機種ごとの既定バインディング。コントローラーを追加するには、[`CONTROLLERS`] に表を1つ追加し、`actions.json` の
//! `default_bindings` に載せる（入力層の `PROFILES` にも1行）。

const BOTH: &[&str] = &["left", "right"];
const LEFT: &[&str] = &["left"];
const RIGHT: &[&str] = &["right"];

/// 要素1つの割り当て: 手、入力部品（`/user/hand/<手>/input/` 以下）、モード、入力とアクションのペア。使わない入力部品も `blocker`
/// に割り当てる（割り当てた部品だけを、ダッシュボードの表示中にゲームへ流さないようにできる）。
type Source = (
    &'static [&'static str],
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

const TRIGGER: Source = (
    BOTH,
    "trigger",
    "trigger",
    &[("pull", "trigger"), ("click", "select")],
);
/// `double` は、同じボタンの `click` とは別の割り当てに書く。同じ割り当てにあると、SteamVR は押し続けている間 `click` を
/// 出さず、長押しを判定できない。
const SHORTCUT: &[(&str, &str)] = &[("double", "shortcut")];
const SHORTCUT_HOLD: &[(&str, &str)] = &[("click", "shortcut_hold")];
const GRAB: &[(&str, &str)] = &[("click", "grab")];
const MENU: &[(&str, &str)] = &[("click", "menu")];
const SCROLL: &[(&str, &str)] = &[("position", "scroll")];
const UNUSED: &[(&str, &str)] = &[("click", "blocker")];
const UNUSED_TOUCH: &[(&str, &str)] = &[("touch", "blocker")];

/// SteamVR の機種名と、その割り当て。
pub(super) const CONTROLLERS: &[(&str, &[Source])] = &[
    (
        "knuckles",
        &[
            TRIGGER,
            (BOTH, "grip", "trigger", GRAB),
            (BOTH, "b", "button", MENU),
            (BOTH, "thumbstick", "joystick", SCROLL),
            (LEFT, "a", "button", SHORTCUT),
            (LEFT, "a", "button", SHORTCUT_HOLD),
            (RIGHT, "a", "button", UNUSED),
            (BOTH, "finger/index", "trigger", UNUSED),
            (BOTH, "finger/middle", "trigger", UNUSED),
            (BOTH, "finger/pinky", "trigger", UNUSED),
            (BOTH, "finger/ring", "trigger", UNUSED),
            (BOTH, "pinch", "button", UNUSED),
            (BOTH, "trackpad", "button", UNUSED),
            (BOTH, "thumbstick", "button", UNUSED),
        ],
    ),
    (
        "oculus_touch",
        &[
            TRIGGER,
            (BOTH, "grip", "trigger", GRAB),
            (
                LEFT,
                "y",
                "button",
                &[("click", "menu"), ("touch", "middle_touch")],
            ),
            (LEFT, "x", "button", SHORTCUT),
            (
                LEFT,
                "x",
                "button",
                &[("click", "shortcut_hold"), ("touch", "right_touch")],
            ),
            (
                RIGHT,
                "b",
                "button",
                &[("click", "menu"), ("touch", "middle_touch")],
            ),
            (RIGHT, "a", "button", &[("touch", "right_touch")]),
            (BOTH, "joystick", "joystick", SCROLL),
            (BOTH, "thumbrest", "button", UNUSED_TOUCH),
            (BOTH, "joystick", "button", UNUSED),
        ],
    ),
    (
        "vive_controller",
        &[
            TRIGGER,
            (BOTH, "grip", "button", GRAB),
            (BOTH, "application_menu", "button", MENU),
            (BOTH, "trackpad", "trackpad", SCROLL),
            (LEFT, "trackpad", "button", SHORTCUT),
            (LEFT, "trackpad", "button", SHORTCUT_HOLD),
            (RIGHT, "trackpad", "button", UNUSED),
        ],
    ),
    (
        "frame_controller",
        &[
            TRIGGER,
            (BOTH, "grip", "trigger", GRAB),
            (LEFT, "dpad_up", "button", MENU),
            (RIGHT, "b", "button", MENU),
            (BOTH, "thumbstick", "joystick", SCROLL),
            (LEFT, "dpad_down", "button", SHORTCUT),
            (LEFT, "dpad_down", "button", SHORTCUT_HOLD),
            (RIGHT, "dpad_up", "button", UNUSED),
            (RIGHT, "dpad_down", "button", UNUSED),
            (BOTH, "dpad_left", "button", UNUSED),
            (BOTH, "dpad_right", "button", UNUSED),
            (BOTH, "menu", "button", UNUSED),
            (BOTH, "view", "button", UNUSED),
            (BOTH, "x", "button", UNUSED),
            (BOTH, "y", "button", UNUSED),
            (RIGHT, "a", "button", UNUSED),
            (BOTH, "bumper", "button", UNUSED),
            (BOTH, "thumbrest", "button", UNUSED_TOUCH),
            (BOTH, "thumbstick", "button", UNUSED),
        ],
    ),
];

/// 機種 `controller` のバインディングのファイル（JSON）のひな型。`{app}` はアプリの識別子に置き換える。
pub(super) fn template(controller: &str, sources: &[Source]) -> String {
    let mut listed = Vec::new();
    for (hands, part, mode, inputs) in sources {
        let inputs: Vec<String> = (inputs.iter())
            .map(|(input, action)| {
                format!(r#""{input}": {{ "output": "/actions/{{app}}/in/{action}" }}"#)
            })
            .collect();
        let inputs = inputs.join(", ");
        // SteamVR は、クリックを割り当てたボタンとトリガーを、既定では押すたびに振動させる。アプリの振動と重なり、アプリの設定でも
        // 止められないので、振幅を0にする。
        let parameters = match *mode {
            "button" | "trigger" => r#""parameters": { "haptic_amplitude": "0" }, "#,
            _ => "",
        };
        listed.extend(hands.iter().map(|hand| {
            format!(
                r#"        {{ "path": "/user/hand/{hand}/input/{part}", "mode": "{mode}", {parameters}"inputs": {{ {inputs} }} }}"#
            )
        }));
    }
    let poses = BOTH.iter().map(|hand| {
        format!(
            r#"        {{ "output": "/actions/{{app}}/in/aim", "path": "/user/hand/{hand}/pose/tip" }}"#
        )
    });
    let haptics = BOTH.iter().map(|hand| {
        format!(
            r#"        {{ "output": "/actions/{{app}}/out/haptic", "path": "/user/hand/{hand}/output/haptic" }}"#
        )
    });
    let skeleton = BOTH.iter().map(|hand| {
        format!(
            r#"        {{ "output": "/actions/{{app}}-hands/in/skeleton_{hand}", "path": "/user/hand/{hand}/input/skeleton/{hand}" }}"#
        )
    });
    format!(
        r#"{{
  "controller_type": "{controller}",
  "bindings": {{
    "/actions/{{app}}": {{
      "sources": [
{}
      ],
      "poses": [
{}
      ],
      "haptics": [
{}
      ],
      "skeleton": [
{}
      ]
    }}
  }}
}}
"#,
        listed.join(",\n"),
        poses.collect::<Vec<_>>().join(",\n"),
        haptics.collect::<Vec<_>>().join(",\n"),
        skeleton.collect::<Vec<_>>().join(",\n"),
    )
}

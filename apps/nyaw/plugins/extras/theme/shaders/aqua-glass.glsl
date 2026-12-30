// role の割り当て: 0 パネル, 1 カード, 2 ボタン, 3 タイル, 4 溝, 5 ノブ, 6 デッキ, 7 見出し, 8 キー, 9 入力欄, 10 副次面, 11 ダイアログ, 12 サイドバー, 13 区切り, 14 屈折ガラス, 15 行・Ghost のホバー
vec3 material_rgb(vec3 base, vec2 uv, vec2 extent, float edge, float role, float state) {
    vec3 accent = accent_color();
    float pressed = clamp(state - 1.0, 0.0, 1.0);
    float hover = clamp(state, 0.0, 1.0) * (1.0 - pressed);
    float tile = step(abs(role - 3.0), 0.5);
    float groove = step(abs(role - 4.0), 0.5);
    float thickness = min(7.0, min(extent.x, extent.y) * (0.085 - 0.012 * tile));
    float depth = clamp(edge / max(1.0, thickness), 0.0, 1.0);
    float sweep = uv.y + 0.085 * uv.x - 0.16 * (uv.x - 0.5) * (uv.x - 0.5);
    float gloss = 1.0 - smoothstep(0.46, 0.48, sweep);
    float flash = 1.0 - smoothstep(0.0, 0.13, abs(uv.x + 0.30 * uv.y - 0.33));
    float lower = smoothstep(0.18, 0.85, uv.y);
    float neutral = 1.0 - smoothstep(0.10, 0.36, max(base.r, max(base.g, base.b)) - min(base.r, min(base.g, base.b)));
    vec3 tinted = base;
    vec3 face = mix(tinted, vec3(1.0), 0.12 * gloss + 0.08 * flash + 0.10 * lower);
    // 丸い縁のスネルの法則による屈折。押下時は法線の傾きを緩める。
    vec2 local = (uv - 0.5) * extent;
    vec2 corner = max(abs(local) - max(extent * 0.5 - thickness * 1.6, vec2(0.0)), vec2(0.0));
    vec2 outward = sign(local) * corner / max(length(corner), 0.001);
    float slope = (1.0 - depth) * (0.96 - pressed * 0.24);
    vec3 normal = vec3(outward * slope, sqrt(1.0 - slope * slope));
    vec3 ray = refract(vec3(0.0, 0.0, -1.0), normal, 1.0 / 1.50);
    vec2 offset = ray.xy * thickness * 2.6 / max(-ray.z, 0.1) - local * 0.025;
    vec4 behind = backdrop(offset);
    float transmission = (0.06 + 0.22 * (1.0 - depth)) * (1.0 - groove);
    vec3 core = mix(face, behind.rgb, transmission * behind.a);
    vec3 highlighted = mix(core, vec3(1.0), (1.0 - depth) * (0.32 - 0.12 * lower));
    vec3 raised = mix(highlighted, vec3(1.0), 0.12 * hover * (1.0 - uv.y));
    vec3 inset = tinted * (0.97 - 0.07 * (1.0 - depth));
    vec3 control = mix(raised, inset, max(pressed, groove));

    // 不透明な陶磁器のキーとタイル。無彩色の縁は隣の色を参照しない。
    float card = step(abs(role - 1.0), 0.5), square = 1.0 - smoothstep(0.5, 2.0, abs(extent.x - extent.y)), solid = max(max(card, tile), max(step(7.5, role), max(step(abs(role - 5.0), 0.5), square * step(1.5, role))));
    float lip = 1.0 - smoothstep(0.0, 1.8, edge);
    vec3 ceramic = base * (0.936 + 0.064 * smoothstep(0.0, 0.76, uv.y));
    ceramic = mix(ceramic, vec3(1.0), 0.16 * neutral * smoothstep(0.64, 0.94, base.r));
    vec3 matte = mix(mix(ceramic, base, card * 0.84), vec3(1.0 - 0.42 * uv.y), lip * 0.74 * neutral);
    float ceramic_fill = max(solid, max(pressed, 1.0 - neutral));
    control = mix(control, matte, ceramic_fill);

    // 左上からの柔らかな減衰。織り目の模様は見出しだけに付ける。
    float falloff = length((uv - vec2(0.03, 0.20)) * vec2(0.80, 1.06));
    vec3 paper = mix(vec3(0.975), vec3(0.75, 0.744, 0.75), smoothstep(0.0, 1.15, falloff));
    // 角丸の曲がる部分でも周囲の縁取りが途切れないようにする。
    vec3 surface = mix(control, paper + lip * (0.065 - 0.105 * uv.y), step(role, 0.5));
    // 文字キーは薄く、修飾キーとデッキはアクセント色を強めに載せる。
    float keyTint = mix(0.18, 0.038, smoothstep(0.91, 0.97, base.r));
    surface = mix(surface, accent, (step(abs(role - 8.0), 0.5)) * keyTint);
    surface = mix(surface, mix(base, accent, 0.32), step(abs(role - 6.0), 0.5));
    surface = mix(surface, base * (0.96 + 0.04 * uv.y) + lip * (0.17 * uv.y - 0.11), step(8.5, role));
    float weave = cos(uv.x * extent.x * 0.56) * cos(uv.y * extent.y * 0.56);
    float streak = 1.0 - smoothstep(0.0, 0.12, abs(uv.x + uv.y * 0.065 - 0.45));
    vec3 fabric = base * (0.98 - 0.12 * uv.y + 0.036 * weave);
    fabric = mix(fabric, vec3(1.0), 0.15 * (1.0 - uv.x) + 0.09 * streak + 0.24 * lip);
    surface = mix(surface, fabric, step(abs(role - 7.0), 0.5));

    // 柔らかなラバーは縁で丸く落ち込み、押すと暗くなる。
    float roll = smoothstep(0.0, min(9.0, extent.y * 0.2), edge);
    float rubber = 0.335 - 0.09 * smoothstep(0.12, 0.70, uv.y) - 0.042 * pressed + hover * 0.07 * (1.0 - uv.y) * (1.0 - uv.y);
    rubber -= (1.0 - roll) * (0.115 + 0.045 * pressed);
    rubber += (1.0 - pressed) * 0.045 * exp(-abs(edge - 2.0) * 0.75) * (1.0 - uv.y);
    surface = mix(surface, vec3(rubber), step(9.5, role));
    surface = mix(surface, vec3(0.976 - 0.112 * uv.y), step(10.5, role));
    // 左からの光で縁を丸め、行と行の間には窪んだ線を入れる。
    surface = mix(surface, vec3(0.986 - 0.076 * uv.x - 0.06 * lip), step(11.5, role));
    surface = mix(surface, vec3(0.845 + 0.155 * step(0.5, uv.y)), step(12.5, role));

    // 光沢のある白いキーキャップ。下端の柔らかなベベルと細い明るい縁を持つ。
    float keycap_bevel = smoothstep(0.68, 0.90, uv.y) * (1.0 - smoothstep(0.93, 1.0, uv.y)), keycap_lip = 1.0 - smoothstep(0.0, 2.0, edge), keycap_lum = 0.985 - (0.145 + 0.03 * hover) * keycap_bevel + 0.015 * (1.0 - smoothstep(0.0, 0.12, uv.y)) + 0.012 * hover;
    float keycap_sheen = (1.0 - smoothstep(0.0, 0.45, uv.y)) * 0.08 * (1.0 - neutral);
    // 白への置換は明るい無彩色だけに限り、暗いパーソナルカラーの明度を保つ。
    vec3 keycap = mix(mix(base, vec3(1.0), neutral * smoothstep(0.45, 0.65, (base.r + base.g + base.b) * 0.3333)) * keycap_lum, vec3(1.0), keycap_lip * (0.3 + 0.5 * neutral)) + vec3(keycap_sheen);
    keycap = keycap * (1.0 - 0.05 * pressed);
    surface = mix(surface, keycap, step(abs(role - 2.0), 0.5));

    // role 15 は行と Ghost ボタンのための屈折ガラスのハイライト。
    vec3 glass_row = mix(behind.rgb * 0.90, vec3(1.0), 0.55 * (1.0 - smoothstep(0.0, 1.3, edge)));
    surface = mix(surface, glass_row, step(abs(role - 15.0), 0.5));

    // role 14 は屈折ガラス面。
    return mix(surface, mix(raised, inset, pressed), step(abs(role - 14.0), 0.5));
}

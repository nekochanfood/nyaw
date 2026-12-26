//! Lottie のすべての機能を使った 1 つのファイル（`features.json`）を再生し、機能ごとに画素を確かめる。
//!
//! `features.json` は、1 つの機能だけを使う 40 × 40 のプリコンポを並べた、普通の Lottie である（lottie-web でも再生できる）。
//! [`CASES`] は、プリコンポの名前ごとに、効いているときの画素の色と、その機能を外す変更を持つ。外したファイルでは
//! 同じ検査が落ちることも確かめるので、機能が効いていないのに通る検査は書けない。機能を増やすときは、`features.json` の
//! `assets` と `layers`、[`CASES`]、必要なら [`INVENTORY`] に足す。

use std::collections::{BTreeSet, HashMap};

use lottie::{Animation, Error, Pixmap, Resource};
use serde_json::{Value, json};

const FILE: &str = include_str!("features.json");

/// 乗算済みの RGBA。
type Color = [f32; 4];

const RED: Color = [1., 0., 0., 1.];
const GREEN: Color = [0., 1., 0., 1.];
const BLUE: Color = [0., 0., 1., 1.];
const YELLOW: Color = [1., 1., 0., 1.];
const WHITE: Color = [1.; 4];
const BLACK: Color = [0., 0., 0., 1.];
const CLEAR: Color = [0.; 4];

/// 機能の名前、確かめる画素（フレーム、x、y、色）、機能を外す変更（JSON の場所と、入れる値。空なら消す）。
type Case = (
    &'static str,
    &'static [(f64, u32, u32, Color)],
    &'static [(&'static str, &'static str)],
);

#[rustfmt::skip]
const CASES: &[Case] = &[
    ("layer-solid", &[(0., 10, 20, RED), (0., 30, 20, CLEAR)], &[("layers/0/sw", "40")]),
    ("layer-null-parent", &[(0., 5, 20, CLEAR), (0., 25, 20, RED)], &[("layers/1/ks/p/k", "[0,0,0]")]),
    ("layer-image", &[(0., 5, 5, RED), (0., 35, 5, GREEN), (0., 5, 35, BLUE), (0., 35, 35, CLEAR)], &[("layers/0/refId", r#""image-blank""#)]),
    ("layer-image-fit", &[(0., 5, 20, RED), (0., 35, 20, GREEN)], &[("layers/0/refId", r#""image-tall""#)]),
    ("layer-precomp-clip", &[(0., 10, 20, RED), (0., 30, 20, CLEAR)], &[("layers/0/w", "40")]),
    ("layer-precomp-stretch", &[(6., 20, 20, CLEAR), (12., 20, 20, RED)], &[("layers/0/sr", "1")]),
    ("layer-precomp-start", &[(6., 20, 20, CLEAR), (9., 20, 20, RED)], &[("layers/0/st", "0")]),
    ("layer-precomp-remap", &[(0., 20, 20, RED)], &[("layers/0/tm/k", "0")]),
    ("layer-interval", &[(4., 20, 20, CLEAR), (5., 20, 20, RED), (10., 20, 20, CLEAR)], &[("layers/0/ip", "0"), ("layers/0/op", "60")]),
    ("layer-hidden", &[(0., 20, 20, BLUE)], &[("layers/0/hd", "false")]),
    ("layer-audio-data", &[(0., 20, 20, RED)], &[("layers/2/hd", "true")]),
    ("transform-anchor", &[(0., 5, 5, CLEAR), (0., 20, 20, RED)], &[("layers/0/ks/a/k", "[0,0,0]")]),
    ("transform-position-curve", &[(10., 20, 2, RED), (10., 20, 20, CLEAR)], &[("layers/0/ks/p/k/0/to", "[0,0,0]"), ("layers/0/ks/p/k/0/ti", "[0,0,0]")]),
    ("transform-position-split", &[(0., 5, 15, RED), (10., 35, 15, RED), (10., 5, 15, CLEAR)], &[("layers/0/ks/p/x", r#"{"a":0,"k":0}"#)]),
    ("transform-scale", &[(0., 35, 5, RED), (0., 35, 15, CLEAR)], &[("layers/0/ks/s/k", "[100,100,100]")]),
    ("transform-rotation", &[(0., 20, 35, RED), (0., 35, 5, CLEAR)], &[("layers/0/ks/r/k", "0")]),
    ("transform-skew", &[(0., 33, 5, RED), (0., 6, 35, RED), (0., 6, 5, CLEAR)], &[("layers/0/ks/sk/k", "0")]),
    ("transform-skew-axis", &[(0., 5, 6, RED), (0., 35, 34, RED), (0., 5, 34, CLEAR)], &[("layers/0/ks/sa/k", "0")]),
    ("transform-opacity", &[(0., 20, 20, [0.5, 0., 0., 0.5])], &[("layers/0/ks/o/k", "100")]),
    ("transform-auto-orient", &[(10., 20, 8, RED), (10., 20, 32, RED), (10., 8, 20, CLEAR)], &[("layers/0/ao", "0")]),
    ("transform-3d-x", &[(0., 20, 14, RED), (0., 20, 6, CLEAR), (0., 3, 20, RED)], &[("layers/0/ks/rx/k", "0")]),
    ("transform-3d-y", &[(0., 14, 20, RED), (0., 6, 20, CLEAR), (0., 20, 3, RED)], &[("layers/0/ks/ry/k", "0")]),
    ("transform-3d-z", &[(0., 20, 4, RED), (0., 4, 20, CLEAR)], &[("layers/0/ks/rz/k", "0")]),
    ("transform-3d-orientation", &[(5., 14, 20, RED), (5., 6, 20, CLEAR)], &[("layers/0/ks/or", r#"{"a":0,"k":[0,0,0]}"#)]),
    ("camera-distance", &[(0., 20, 20, RED), (0., 12, 20, CLEAR)], &[("layers/1/ks/p/k", "[20,20,0]")]),
    ("camera-perspective", &[(0., 30, 20, RED), (0., 30, 39, RED), (0., 12, 39, CLEAR), (0., 12, 20, RED)], &[("layers/1/ks/ry/k", "0")]),
    ("camera-orbit", &[(0., 20, 20, RED), (0., 12, 20, CLEAR), (0., 28, 20, CLEAR)], &[("layers/0/ks/p/k", "[20,20,-100]")]),
    ("camera-depth-order", &[(0., 20, 20, BLUE)], &[("layers/1/ks/p/k/2", "-10")]),
    ("mask-none", &[(0., 30, 20, RED)], &[("layers/0/masksProperties/0/mode", r#""a""#)]),
    ("mask-add", &[(0., 5, 35, RED), (0., 35, 5, RED), (0., 35, 35, CLEAR)], &[("layers/0/masksProperties/1/mode", r#""n""#)]),
    ("mask-subtract", &[(0., 10, 20, CLEAR), (0., 30, 20, RED)], &[("layers/0/masksProperties/0/mode", r#""a""#)]),
    ("mask-intersect", &[(0., 5, 5, RED), (0., 35, 5, CLEAR), (0., 5, 35, CLEAR)], &[("layers/0/masksProperties/1/mode", r#""a""#)]),
    ("mask-lighten", &[(0., 5, 5, [0.6, 0., 0., 0.6]), (0., 35, 5, [0.4, 0., 0., 0.4]), (0., 5, 35, [0.6, 0., 0., 0.6]), (0., 35, 35, CLEAR)], &[("layers/0/masksProperties/1/mode", r#""a""#)]),
    ("mask-darken", &[(0., 5, 5, [0.4, 0., 0., 0.4]), (0., 35, 5, CLEAR), (0., 5, 35, CLEAR)], &[("layers/0/masksProperties/1/mode", r#""a""#)]),
    ("mask-difference", &[(0., 5, 5, CLEAR), (0., 35, 5, RED), (0., 5, 35, RED), (0., 35, 35, CLEAR)], &[("layers/0/masksProperties/1/mode", r#""a""#)]),
    ("mask-opacity", &[(0., 10, 20, [0.5, 0., 0., 0.5]), (0., 30, 20, CLEAR)], &[("layers/0/masksProperties/0/o/k", "100")]),
    ("mask-inverted", &[(0., 20, 20, CLEAR), (0., 5, 5, RED)], &[("layers/0/masksProperties/0/inv", "false")]),
    ("mask-expand", &[(0., 9, 20, RED), (0., 20, 31, RED), (0., 4, 20, CLEAR)], &[("layers/0/masksProperties/0/x/k", "0")]),
    ("mask-shrink", &[(0., 9, 20, CLEAR), (0., 20, 20, RED), (0., 16, 16, RED)], &[("layers/0/masksProperties/0/x/k", "0")]),
    ("matte-alpha", &[(0., 10, 20, RED), (0., 30, 20, CLEAR)], &[("layers/1/tt", "0")]),
    ("matte-alpha-inverted", &[(0., 10, 20, CLEAR), (0., 30, 20, RED)], &[("layers/1/tt", "1")]),
    ("matte-luma", &[(0., 10, 20, [0.5, 0., 0., 0.5]), (0., 30, 20, CLEAR)], &[("layers/1/tt", "1")]),
    ("matte-luma-inverted", &[(0., 10, 20, CLEAR), (0., 30, 20, RED)], &[("layers/1/tt", "3")]),
    ("matte-parent", &[(0., 10, 30, RED), (0., 30, 30, CLEAR), (0., 30, 10, BLUE)], &[("layers/0/tt", "0")]),
    ("blend-multiply", &[(0., 10, 20, [0.32, 0.24, 0.1, 1.]), (0., 30, 20, [0.8, 0.4, 0.2, 1.])], &[("layers/0/bm", "0")]),
    ("blend-screen", &[(0., 10, 20, [0.88, 0.76, 0.602, 1.]), (0., 30, 20, [0.8, 0.4, 0.2, 1.])], &[("layers/0/bm", "0")]),
    ("blend-overlay", &[(0., 10, 20, [0.76, 0.48, 0.201, 1.]), (0., 30, 20, [0.8, 0.4, 0.2, 1.])], &[("layers/0/bm", "0")]),
    ("blend-darken", &[(0., 10, 20, [0.4, 0.4, 0.2, 1.]), (0., 30, 20, [0.8, 0.4, 0.2, 1.])], &[("layers/0/bm", "0")]),
    ("blend-lighten", &[(0., 10, 20, [0.8, 0.6, 0.502, 1.]), (0., 30, 20, [0.8, 0.4, 0.2, 1.])], &[("layers/0/bm", "0")]),
    ("blend-color-dodge", &[(0., 10, 20, [1., 1., 0.402, 1.]), (0., 30, 20, [0.8, 0.4, 0.2, 1.])], &[("layers/0/bm", "0")]),
    ("blend-color-burn", &[(0., 10, 20, [0.5, 0., 0., 1.]), (0., 30, 20, [0.8, 0.4, 0.2, 1.])], &[("layers/0/bm", "0")]),
    ("blend-hard-light", &[(0., 10, 20, [0.64, 0.52, 0.203, 1.]), (0., 30, 20, [0.8, 0.4, 0.2, 1.])], &[("layers/0/bm", "0")]),
    ("blend-soft-light", &[(0., 10, 20, [0.768, 0.446, 0.201, 1.]), (0., 30, 20, [0.8, 0.4, 0.2, 1.])], &[("layers/0/bm", "0")]),
    ("blend-difference", &[(0., 10, 20, [0.4, 0.2, 0.302, 1.]), (0., 30, 20, [0.8, 0.4, 0.2, 1.])], &[("layers/0/bm", "0")]),
    ("blend-exclusion", &[(0., 10, 20, [0.56, 0.52, 0.501, 1.]), (0., 30, 20, [0.8, 0.4, 0.2, 1.])], &[("layers/0/bm", "0")]),
    ("blend-hue", &[(0., 10, 20, [0.11, 0.71, 0.416, 1.]), (0., 30, 20, [0.8, 0.4, 0.2, 1.])], &[("layers/0/bm", "0")]),
    ("blend-saturation", &[(0., 10, 20, [0.599, 0.465, 0.399, 1.]), (0., 30, 20, [0.8, 0.4, 0.2, 1.])], &[("layers/0/bm", "0")]),
    ("blend-color", &[(0., 10, 20, [0.309, 0.611, 0.411, 1.]), (0., 30, 20, [0.8, 0.4, 0.2, 1.])], &[("layers/0/bm", "0")]),
    ("blend-luminosity", &[(0., 10, 20, [0.831, 0.431, 0.231, 1.]), (0., 30, 20, [0.8, 0.4, 0.2, 1.])], &[("layers/0/bm", "0")]),
    ("blend-add", &[(0., 10, 20, [1., 1., 0.702, 1.]), (0., 30, 20, [0.8, 0.4, 0.2, 1.])], &[("layers/0/bm", "0")]),
    ("blend-hard-mix", &[(0., 10, 20, YELLOW), (0., 30, 20, [0.8, 0.4, 0.2, 1.])], &[("layers/0/bm", "0")]),
    ("shape-path", &[(0., 8, 8, RED), (0., 32, 32, CLEAR)], &[("layers/0/shapes/0/ks/k/c", "false"), ("layers/0/shapes/0/ks/k/v", "[[0,0],[0,0],[0,0]]")]),
    ("shape-path-curve", &[(0., 20, 10, RED), (0., 2, 4, CLEAR)], &[("layers/0/shapes/0/ks/k/o", "[[0,0],[0,0]]"), ("layers/0/shapes/0/ks/k/i", "[[0,0],[0,0]]")]),
    ("shape-ellipse", &[(0., 20, 20, RED), (0., 3, 20, RED), (0., 3, 12, CLEAR)], &[("layers/0/shapes/0/s/k", "[40,40]")]),
    ("shape-rect", &[(0., 12, 7, RED), (0., 5, 20, CLEAR)], &[("layers/0/shapes/0/s/k", "[40,40]")]),
    ("shape-rect-rounded", &[(0., 20, 2, RED), (0., 3, 3, CLEAR)], &[("layers/0/shapes/0/r/k", "0")]),
    ("shape-star", &[(0., 20, 4, RED), (0., 33, 20, RED), (0., 30, 10, CLEAR)], &[("layers/0/shapes/0/ir/k", "20")]),
    ("shape-star-roundness", &[(0., 25, 3, RED), (0., 20, 20, RED)], &[("layers/0/shapes/0/os/k", "0")]),
    ("shape-polygon", &[(0., 20, 4, RED), (0., 29, 11, RED), (0., 34, 6, CLEAR)], &[("layers/0/shapes/0/sy", "1"), ("layers/0/shapes/0/ir", r#"{"a":0,"k":5}"#)]),
    ("shape-direction", &[(0., 8, 20, RED), (0., 32, 20, CLEAR)], &[("layers/0/shapes/0/d", "1")]),
    ("shape-group", &[(0., 25, 20, RED), (0., 5, 20, CLEAR)], &[("layers/0/shapes/0/it/2/p/k", "[0,0]")]),
    ("shape-group-opacity", &[(0., 5, 20, [0., 0., 0.5, 0.5]), (0., 15, 20, [0., 0., 0.5, 0.5]), (0., 30, 20, [0.5, 0., 0., 0.5])], &[("layers/0/shapes/0/it/4/o/k", "100")]),
    ("shape-order", &[(0., 10, 20, BLUE), (0., 30, 20, RED)], &[("layers/0/shapes/0/it/1/hd", "true")]),
    ("shape-fill-even-odd", &[(0., 20, 20, CLEAR), (0., 5, 5, RED)], &[("layers/0/shapes/2/r", "1")]),
    ("shape-fill-opacity", &[(0., 20, 20, [0.5, 0., 0., 0.5])], &[("layers/0/shapes/1/o/k", "100")]),
    ("shape-blend", &[(0., 10, 20, [0.32, 0.24, 0.1, 1.]), (0., 30, 20, [0.8, 0.4, 0.2, 1.])], &[("layers/0/shapes/0/it/1/bm", "0")]),
    ("shape-group-blend", &[(0., 10, 20, [0.32, 0.24, 0.1, 1.]), (0., 30, 20, [0.8, 0.4, 0.2, 1.])], &[("layers/0/shapes/0/bm", "0")]),
    ("shape-no-style", &[(0., 10, 20, CLEAR), (0., 30, 20, RED)], &[("layers/0/shapes/1", r#"{"ty":"fl","c":{"a":0,"k":[0,0,1,1]},"o":{"a":0,"k":100},"r":1,"bm":0}"#)]),
    ("shape-hidden", &[(0., 20, 20, RED)], &[("layers/0/shapes/1/hd", "false")]),
    ("gradient-linear", &[(0., 1, 20, [0.96, 0., 0.04, 1.]), (0., 20, 20, [0.49, 0., 0.51, 1.]), (0., 38, 20, [0.04, 0., 0.96, 1.])], &[("layers/0/shapes/1/g/k/k", "[0,1,0,0,1,1,0,0]")]),
    ("gradient-radial", &[(0., 20, 20, [0.97, 0., 0.03, 1.]), (0., 1, 20, [0.08, 0., 0.92, 1.]), (0., 20, 1, [0.08, 0., 0.92, 1.])], &[("layers/0/shapes/1/t", "1")]),
    ("gradient-highlight", &[(0., 20, 36, [0.86, 0., 0.14, 1.]), (0., 20, 20, [0.55, 0., 0.45, 1.])], &[("layers/0/shapes/1/h/k", "0")]),
    ("gradient-opacity", &[(0., 1, 20, [0.93, 0., 0., 0.93]), (0., 10, 20, [0.48, 0., 0., 0.48]), (0., 30, 20, CLEAR)], &[("layers/0/shapes/1/g/k/k", "[0,1,0,0,1,1,0,0]")]),
    ("stroke-width", &[(0., 20, 17, RED), (0., 20, 23, RED), (0., 20, 12, CLEAR)], &[("layers/0/shapes/1/w/k", "2")]),
    ("stroke-cap-butt", &[(0., 20, 20, RED), (0., 6, 20, CLEAR), (0., 5, 13, CLEAR)], &[("layers/0/shapes/1/lc", "3")]),
    ("stroke-cap-round", &[(0., 20, 20, RED), (0., 6, 20, RED), (0., 5, 13, CLEAR)], &[("layers/0/shapes/1/lc", "1")]),
    ("stroke-cap-square", &[(0., 20, 20, RED), (0., 6, 20, RED), (0., 5, 13, RED)], &[("layers/0/shapes/1/lc", "1")]),
    ("stroke-join-miter", &[(0., 20, 20, RED), (0., 36, 3, RED), (0., 34, 6, RED)], &[("layers/0/shapes/1/lj", "3")]),
    ("stroke-join-round", &[(0., 20, 20, RED), (0., 36, 3, CLEAR), (0., 34, 6, RED)], &[("layers/0/shapes/1/lj", "1")]),
    ("stroke-join-bevel", &[(0., 20, 20, RED), (0., 36, 3, CLEAR), (0., 34, 6, CLEAR)], &[("layers/0/shapes/1/lj", "1")]),
    ("stroke-miter-limit", &[(0., 20, 20, RED), (0., 36, 3, CLEAR)], &[("layers/0/shapes/1/ml", "4")]),
    ("stroke-miter-limit-animated", &[(0., 20, 20, RED), (0., 36, 3, CLEAR)], &[("layers/0/shapes/1/ml2", "")]),
    ("stroke-dash", &[(0., 5, 20, RED), (0., 12, 20, CLEAR), (0., 20, 20, RED), (0., 27, 20, CLEAR)], &[("layers/0/shapes/1/d", "")]),
    ("stroke-dash-offset", &[(0., 5, 20, CLEAR), (0., 15, 20, RED), (0., 25, 20, CLEAR)], &[("layers/0/shapes/1/d/2/v/k", "0")]),
    ("stroke-gradient", &[(0., 1, 20, [0.96, 0., 0.04, 1.]), (0., 38, 20, [0.04, 0., 0.96, 1.]), (0., 20, 5, CLEAR)], &[("layers/0/shapes/1/g/k/k", "[0,1,0,0,1,1,0,0]")]),
    ("stroke-uneven-scale", &[(0., 17, 5, RED), (0., 23, 5, RED), (0., 10, 27, CLEAR), (0., 10, 30, RED)], &[("layers/0/ks/s/k", "[100,100,100]")]),
    ("trim", &[(0., 5, 20, CLEAR), (0., 15, 20, RED), (0., 25, 20, CLEAR)], &[("layers/0/shapes/1/s/k", "0"), ("layers/0/shapes/1/e/k", "100")]),
    ("trim-offset", &[(0., 5, 20, RED), (0., 15, 20, CLEAR), (0., 35, 20, RED)], &[("layers/0/shapes/1/o/k", "0")]),
    ("trim-together", &[(0., 10, 10, RED), (0., 30, 10, CLEAR), (0., 10, 30, RED), (0., 30, 30, CLEAR)], &[("layers/0/shapes/2/m", "2")]),
    ("trim-in-turn", &[(0., 10, 10, RED), (0., 30, 10, RED), (0., 10, 30, CLEAR), (0., 30, 30, CLEAR)], &[("layers/0/shapes/2/m", "1")]),
    ("round-corners", &[(0., 20, 2, RED), (0., 3, 3, CLEAR)], &[("layers/0/shapes/1/r/k", "0")]),
    ("pucker", &[(0., 20, 20, RED), (0., 3, 3, CLEAR)], &[("layers/0/shapes/1/a/k", "0")]),
    ("bloat", &[(0., 20, 20, RED), (0., 20, 13, CLEAR), (0., 13, 20, CLEAR)], &[("layers/0/shapes/1/a/k", "0")]),
    ("zigzag", &[(0., 10, 10, RED), (0., 20, 30, RED), (0., 30, 10, RED), (0., 10, 20, CLEAR)], &[("layers/0/shapes/1/s/k", "0")]),
    ("zigzag-smooth", &[(0., 20, 10, RED), (0., 15, 10, RED), (0., 25, 10, RED)], &[("layers/0/shapes/1/pt/k", "1")]),
    ("offset-path", &[(0., 8, 20, RED), (0., 7, 7, RED), (0., 2, 20, CLEAR)], &[("layers/0/shapes/1/a/k", "0")]),
    ("offset-path-inward", &[(0., 20, 20, RED), (0., 8, 20, CLEAR)], &[("layers/0/shapes/1/a/k", "0")]),
    ("offset-path-round", &[(0., 5, 20, RED), (0., 5, 5, CLEAR), (0., 8, 8, RED)], &[("layers/0/shapes/1/lj", "1")]),
    ("twist", &[(0., 20, 20, RED), (0., 26, 9, RED), (0., 13, 27, RED), (0., 14, 9, CLEAR)], &[("layers/0/shapes/1/a/k", "0")]),
    ("merge-add", &[(0., 20, 20, RED), (0., 5, 20, RED), (0., 35, 20, RED)], &[("layers/0/shapes/2/hd", "true")]),
    ("merge-subtract", &[(0., 5, 20, RED), (0., 20, 20, CLEAR), (0., 35, 20, CLEAR)], &[("layers/0/shapes/2/mm", "1")]),
    ("merge-intersect", &[(0., 5, 20, CLEAR), (0., 20, 20, RED), (0., 35, 20, CLEAR)], &[("layers/0/shapes/2/mm", "1")]),
    ("merge-exclude", &[(0., 5, 20, RED), (0., 20, 20, CLEAR), (0., 35, 20, RED)], &[("layers/0/shapes/2/mm", "1")]),
    ("merge-join", &[(0., 5, 20, RED), (0., 20, 20, RED), (0., 35, 20, RED)], &[("layers/0/shapes/2/hd", "true")]),
    ("repeater", &[(0., 5, 20, RED), (0., 11, 20, CLEAR), (0., 17, 20, RED), (0., 29, 20, RED)], &[("layers/0/shapes/2/c/k", "1")]),
    ("repeater-transform", &[(0., 20, 7, RED), (0., 33, 20, RED), (0., 20, 33, RED), (0., 7, 20, RED)], &[("layers/0/shapes/2/tr/r/k", "0")]),
    ("repeater-scale", &[(0., 5, 5, RED)], &[("layers/0/shapes/2/tr/s/k", "[100,100]")]),
    ("repeater-offset", &[(0., 5, 20, CLEAR), (0., 29, 20, RED)], &[("layers/0/shapes/2/o/k", "0")]),
    ("repeater-opacity", &[(0., 5, 20, RED), (0., 17, 20, [0.5, 0., 0., 0.5]), (0., 29, 20, CLEAR)], &[("layers/0/shapes/2/tr/eo/k", "100")]),
    ("repeater-below", &[(0., 20, 20, [0.32, 0., 0.68, 1.])], &[("layers/0/shapes/2/m", "2")]),
    ("repeater-above", &[(0., 20, 20, [0.65, 0., 0.35, 1.])], &[("layers/0/shapes/2/m", "1")]),
    ("keyframe-linear", &[(0., 5, 20, RED), (5., 20, 20, RED), (10., 35, 20, RED)], &[("layers/0/ks/p", r#"{"a":0,"k":[0,0,0]}"#)]),
    ("keyframe-hold", &[(9., 5, 20, RED), (10., 35, 20, RED)], &[("layers/0/ks/p/k/0/h", "0")]),
    ("keyframe-ease", &[(5., 5, 20, RED), (5., 20, 20, CLEAR)], &[("layers/0/ks/p/k/0/o/x", "[0]"), ("layers/0/ks/p/k/0/i/y", "[1]")]),
    ("keyframe-ease-by-axis", &[(5., 20, 5, RED), (5., 5, 20, CLEAR)], &[("layers/0/ks/s/k/0/o/x", "[0,0,0]"), ("layers/0/ks/s/k/0/i/y", "[1,1,1]")]),
    ("keyframe-end-value", &[(0., 5, 20, RED), (5., 20, 20, RED), (10., 35, 20, RED)], &[("layers/0/ks/p", r#"{"a":0,"k":[0,0,0]}"#)]),
    ("keyframe-path", &[(5., 20, 20, RED), (5., 5, 20, CLEAR)], &[("layers/0/shapes/0/ks", r#"{"a":0,"k":{"c":true,"v":[[0,0],[10,0],[10,40],[0,40]],"i":[[0,0],[0,0],[0,0],[0,0]],"o":[[0,0],[0,0],[0,0],[0,0]]}}"#)]),
    ("keyframe-color", &[(5., 20, 20, [0.5, 0., 0.5, 1.])], &[("layers/0/shapes/1/c", r#"{"a":0,"k":[1,0,0,1]}"#)]),
    ("keyframe-gradient", &[(5., 20, 20, [0.5, 0., 0.5, 1.])], &[("layers/0/shapes/1/g/k", r#"{"a":0,"k":[0,1,0,0,1,1,0,0]}"#)]),
    ("slot", &[(0., 20, 20, RED)], &[("layers/0/shapes/1/c/sid", r#""none""#)]),
    ("motion-blur", &[(5., 29, 20, [0.56, 0., 0., 0.56]), (5., 36, 20, CLEAR)], &[("layers/0/mb", "false")]),
    ("effect-tint", &[(0., 10, 20, [0.61, 0., 0.39, 1.]), (0., 30, 20, GREEN)], &[("layers/0/ef/0/en", "0"), ("layers/1/ef/0/en", "0")]),
    ("effect-fill", &[(0., 10, 20, BLUE), (0., 30, 20, CLEAR)], &[("layers/0/ef/0/ef/2/v/k", "[1,0,0,1]")]),
    ("effect-stroke", &[(0., 20, 20, BLUE), (0., 20, 5, RED)], &[("layers/0/ef/0/ef/4/v/k", "0")]),
    ("effect-stroke-range", &[(0., 8, 20, RED), (0., 30, 20, BLUE)], &[("layers/0/ef/0/ef/7/v/k", "0")]),
    ("effect-stroke-on-transparent", &[(0., 20, 20, BLUE), (0., 20, 5, CLEAR)], &[("layers/0/ef/0/ef/10/v/k", "1")]),
    ("effect-stroke-reveal", &[(0., 20, 20, RED), (0., 20, 5, CLEAR)], &[("layers/0/ef/0/ef/10/v/k", "1")]),
    ("effect-tritone", &[(0., 10, 10, RED), (0., 30, 10, BLUE), (0., 20, 30, [0.47, 0.53, 0., 1.])], &[("layers/0/ef/0/en", "0"), ("layers/1/ef/0/en", "0"), ("layers/2/ef/0/en", "0")]),
    ("effect-levels", &[(0., 10, 20, BLACK), (0., 30, 20, WHITE)], &[("layers/0/ef/0/ef/6/v/k", "0"), ("layers/0/ef/0/ef/7/v/k", "1"), ("layers/1/ef/0/ef/6/v/k", "0"), ("layers/1/ef/0/ef/7/v/k", "1")]),
    ("effect-levels-channels", &[(0., 20, 20, [0.707, 1., 0.5, 1.])], &[("layers/0/ef/0/en", "0")]),
    ("effect-drop-shadow", &[(0., 10, 10, RED), (0., 30, 30, BLUE), (0., 33, 8, CLEAR)], &[("layers/0/ef/0/en", "0")]),
    ("effect-drop-shadow-soft", &[(0., 10, 15, RED), (0., 35, 15, [0., 0., 0.45, 0.45])], &[("layers/0/ef/0/ef/4/v/k", "0")]),
    ("effect-radial-wipe", &[(0., 30, 20, CLEAR), (0., 10, 20, RED)], &[("layers/0/ef/0/ef/0/v/k", "0")]),
    ("effect-radial-wipe-both", &[(0., 20, 8, CLEAR), (0., 20, 32, RED), (0., 32, 12, CLEAR)], &[("layers/0/ef/0/ef/3/v/k", "1")]),
    ("effect-displacement", &[(0., 5, 20, CLEAR), (0., 15, 20, RED)], &[("layers/0/ef/0/ef/1/v/k", "11")]),
    ("effect-displacement-wrap", &[(0., 20, 38, RED)], &[("layers/0/ef/0/ef/6/v/k", "0")]),
    ("effect-set-matte", &[(0., 10, 20, RED), (0., 30, 20, CLEAR)], &[("layers/0/ef/0/en", "0")]),
    ("effect-set-matte-channel", &[(0., 10, 20, [0.5, 0., 0., 0.5]), (0., 30, 20, CLEAR)], &[("layers/0/ef/0/ef/1/v/k", "4")]),
    ("effect-set-matte-inverted", &[(0., 10, 20, CLEAR), (0., 30, 20, RED)], &[("layers/0/ef/0/ef/2/v/k", "0")]),
    ("effect-blur", &[(0., 5, 20, RED), (0., 20, 20, [0.43, 0., 0., 0.43]), (0., 32, 20, CLEAR)], &[("layers/0/ef/0/ef/0/v/k", "0")]),
    ("effect-blur-horizontal", &[(0., 25, 15, [0.43, 0., 0., 0.43]), (0., 15, 25, CLEAR), (0., 15, 24, [0.98, 0., 0., 0.98])], &[("layers/0/ef/0/ef/1/v/k", "3")]),
    ("effect-blur-vertical", &[(0., 15, 25, [0.43, 0., 0., 0.43]), (0., 25, 15, CLEAR)], &[("layers/0/ef/0/ef/1/v/k", "2")]),
    ("effect-blur-edges", &[(0., 0, 20, RED), (0., 20, 0, RED)], &[("layers/0/ef/0/ef/2/v/k", "0")]),
    ("effect-twirl", &[(0., 30, 20, RED), (0., 10, 20, RED), (0., 20, 10, CLEAR)], &[("layers/0/ef/0/ef/0/v/k", "0")]),
    ("effect-ripple", &[(0., 26, 20, RED), (0., 20, 14, RED), (0., 32, 20, CLEAR)], &[("layers/0/ef/0/ef/5/v/k", "0")]),
    ("effect-spherize", &[(0., 20, 20, RED), (0., 25, 20, RED), (0., 35, 20, CLEAR)], &[("layers/0/ef/0/ef/0/v/k", "0")]),
    ("effect-bulge", &[(0., 20, 20, RED), (0., 28, 20, RED), (0., 38, 20, CLEAR)], &[("layers/0/ef/0/ef/3/v/k", "0")]),
    ("effect-wave", &[(0., 5, 30, RED), (0., 15, 10, RED), (0., 5, 20, CLEAR)], &[("layers/0/ef/0/ef/1/v/k", "0")]),
    ("effect-transform", &[(0., 25, 30, [0.5, 0., 0., 0.5]), (0., 5, 5, CLEAR)], &[("layers/0/ef/0/en", "0")]),
    ("effect-order", &[(0., 20, 20, RED)], &[("layers/0/ef/0/en", "0")]),
    ("style-stroke", &[(0., 20, 20, RED), (0., 7, 20, BLUE), (0., 2, 20, CLEAR)], &[("layers/0/sy", "[]")]),
    ("style-drop-shadow", &[(0., 20, 20, RED), (0., 35, 35, BLUE), (0., 5, 5, CLEAR)], &[("layers/0/sy", "[]")]),
    ("style-inner-shadow", &[(0., 12, 20, BLUE), (0., 20, 20, RED), (0., 28, 20, RED), (0., 5, 20, CLEAR)], &[("layers/0/sy", "[]")]),
    ("style-outer-glow", &[(0., 20, 20, RED), (0., 6, 20, YELLOW), (0., 1, 20, CLEAR)], &[("layers/0/sy", "[]")]),
    ("style-inner-glow", &[(0., 20, 20, RED), (0., 12, 20, YELLOW), (0., 5, 20, CLEAR)], &[("layers/0/sy", "[]")]),
    ("style-inner-glow-center", &[(0., 20, 20, YELLOW), (0., 12, 20, RED)], &[("layers/0/sy/0/sr/k", "1")]),
    ("style-bevel", &[(0., 12, 20, [0.98, 0.98, 0.98, 1.]), (0., 20, 20, [0.5, 0.5, 0.5, 1.]), (0., 28, 20, BLACK)], &[("layers/0/sy", "[]")]),
    ("style-satin", &[(0., 12, 20, BLUE), (0., 20, 20, RED), (0., 28, 20, BLUE)], &[("layers/0/sy", "[]")]),
    ("style-color-overlay", &[(0., 20, 20, [0.5, 0.5, 0., 1.]), (0., 5, 20, CLEAR)], &[("layers/0/sy", "[]")]),
    ("style-blend", &[(0., 20, 20, GREEN)], &[("layers/0/sy/0/bm/k", "0")]),
    ("style-gradient-overlay", &[(0., 11, 20, [0., 0.93, 0.07, 1.]), (0., 20, 20, [0., 0.48, 0.52, 1.]), (0., 28, 20, [0., 0.07, 0.93, 1.])], &[("layers/0/sy", "[]")]),
    ("text-glyphs", &[(0., 10, 20, RED), (0., 25, 20, RED), (0., 19, 20, CLEAR), (0., 35, 20, CLEAR)], &[("layers/0/t/d/k/0/s/t", r#""B""#)]),
    ("text-size", &[(0., 30, 15, RED)], &[("layers/0/t/d/k/0/s/s", "20")]),
    ("text-glyph-comp", &[(0., 10, 20, GREEN), (0., 1, 20, CLEAR)], &[("layers/0/t/d/k/0/s/t", r#""A""#)]),
    ("text-justify-right", &[(0., 30, 20, RED)], &[("layers/0/t/d/k/0/s/j", "0")]),
    ("text-justify-center", &[(0., 20, 20, RED), (0., 14, 20, RED), (0., 26, 20, RED), (0., 32, 20, CLEAR)], &[("layers/0/t/d/k/0/s/j", "0")]),
    ("text-wrap", &[(0., 10, 8, RED), (0., 10, 30, RED), (0., 30, 8, CLEAR)], &[("layers/0/t/d/k/0/s/sz", "[100,40]")]),
    ("text-justify-last-left", &[(0., 5, 8, RED), (0., 35, 8, RED), (0., 5, 30, RED), (0., 25, 30, RED)], &[("layers/0/t/d/k/0/s/j", "0")]),
    ("text-justify-last-right", &[(0., 5, 8, RED), (0., 35, 8, RED), (0., 15, 30, RED), (0., 35, 30, RED)], &[("layers/0/t/d/k/0/s/j", "0")]),
    ("text-justify-last-center", &[(0., 5, 8, RED), (0., 35, 8, RED), (0., 10, 30, RED), (0., 30, 30, RED)], &[("layers/0/t/d/k/0/s/j", "0")]),
    ("text-justify-last-full", &[(0., 5, 8, RED), (0., 35, 8, RED), (0., 5, 30, RED), (0., 35, 30, RED)], &[("layers/0/t/d/k/0/s/j", "3")]),
    ("text-tracking", &[(0., 5, 20, RED), (0., 15, 20, CLEAR), (0., 25, 20, RED)], &[("layers/0/t/d/k/0/s/tr", "0")]),
    ("text-line-height", &[(0., 5, 8, RED), (0., 5, 30, RED), (0., 5, 17, CLEAR)], &[("layers/0/t/d/k/0/s/lh", "10")]),
    ("text-baseline-shift", &[(0., 5, 20, RED), (0., 5, 35, CLEAR)], &[("layers/0/t/d/k/0/s/ls", "0")]),
    ("text-all-caps", &[(0., 10, 18, RED)], &[("layers/0/t/d/k/0/s/ca", "0")]),
    ("text-small-caps", &[(0., 8, 20, RED), (0., 8, 15, CLEAR)], &[("layers/0/t/d/k/0/s/ca", "0")]),
    ("text-stroke", &[(0., 1, 20, BLUE), (0., 3, 20, BLUE), (0., 10, 20, RED)], &[("layers/0/t/d/k/0/s/sw", "0.001")]),
    ("text-stroke-under-fill", &[(0., 1, 20, BLUE), (0., 3, 20, RED), (0., 10, 20, RED)], &[("layers/0/t/d/k/0/s/of", "true")]),
    ("text-keyframes", &[(9., 15, 20, RED), (10., 15, 20, CLEAR), (10., 5, 20, RED)], &[("layers/0/t/d/k/1/s/t", r#""A""#)]),
    ("text-animator-position", &[(0., 5, 28, CLEAR), (0., 25, 10, RED)], &[("layers/0/t/a", "[]")]),
    ("text-animator-anchor", &[(0., 5, 8, RED), (0., 5, 27, CLEAR)], &[("layers/0/t/a", "[]")]),
    ("text-animator-scale", &[(0., 1, 26, RED), (0., 9, 26, RED), (0., 5, 18, CLEAR)], &[("layers/0/t/a", "[]")]),
    ("text-animator-rotation", &[(0., 15, 28, RED), (0., 5, 16, CLEAR)], &[("layers/0/t/a", "[]")]),
    ("text-animator-skew", &[(0., 16, 17, RED), (0., 3, 17, CLEAR)], &[("layers/0/t/a", "[]")]),
    ("text-animator-rotate-x", &[(0., 5, 26, RED), (0., 5, 18, CLEAR)], &[("layers/0/t/a", "[]")]),
    ("text-animator-rotate-y", &[(0., 10, 20, RED), (0., 4, 20, CLEAR)], &[("layers/0/t/a", "[]")]),
    ("text-animator-opacity", &[(0., 5, 20, CLEAR)], &[("layers/0/t/a", "[]")]),
    ("text-animator-fill-color", &[(0., 5, 20, BLUE)], &[("layers/0/t/a", "[]")]),
    ("text-animator-fill-hue", &[(0., 5, 20, GREEN)], &[("layers/0/t/a", "[]")]),
    ("text-animator-fill-saturation", &[(0., 5, 20, WHITE)], &[("layers/0/t/a", "[]")]),
    ("text-animator-fill-brightness", &[(0., 5, 20, [0.5, 0., 0., 1.])], &[("layers/0/t/a", "[]")]),
    ("text-animator-fill-opacity", &[(0., 5, 20, [0.5, 0., 0., 0.5])], &[("layers/0/t/a", "[]")]),
    ("text-animator-stroke-width", &[(0., 5, 20, RED), (0., 0, 20, RED)], &[("layers/0/t/a", "[]")]),
    ("text-animator-stroke-color", &[(0., 1, 20, BLUE)], &[("layers/0/t/a", "[]")]),
    ("text-animator-stroke-hue", &[(0., 1, 20, GREEN)], &[("layers/0/t/a", "[]")]),
    ("text-animator-stroke-saturation", &[(0., 1, 20, WHITE)], &[("layers/0/t/a", "[]")]),
    ("text-animator-stroke-brightness", &[(0., 1, 20, [0.5, 0., 0., 1.])], &[("layers/0/t/a", "[]")]),
    ("text-animator-stroke-opacity", &[(0., 1, 20, [0.5, 0., 0., 0.5])], &[("layers/0/t/a", "[]")]),
    ("text-animator-tracking", &[(0., 15, 20, CLEAR), (0., 25, 20, RED)], &[("layers/0/t/a", "[]")]),
    ("text-animator-blur", &[(0., 18, 20, [0.43, 0., 0., 0.43]), (0., 10, 22, [0.95, 0., 0., 0.95])], &[("layers/0/t/a", "[]")]),
    ("text-animator-line-spacing", &[(0., 2, 6, RED), (0., 2, 17, CLEAR), (0., 2, 25, RED)], &[("layers/0/t/a", "[]")]),
    ("text-selector-square", &[(0., 7, 16, RED), (0., 12, 16, CLEAR), (0., 27, 16, CLEAR), (0., 32, 16, RED)], &[("layers/0/t/a/0/s/s/k", "0")]),
    ("text-selector-ramp-up", &[(0., 2, 16, [0.94, 0., 0., 0.94]), (0., 17, 16, [0.56, 0., 0., 0.56]), (0., 37, 16, [0.06, 0., 0., 0.06])], &[("layers/0/t/a/0/s/sh", "1")]),
    ("text-selector-ramp-down", &[(0., 2, 16, [0.06, 0., 0., 0.06]), (0., 22, 16, [0.56, 0., 0., 0.56]), (0., 37, 16, [0.94, 0., 0., 0.94])], &[("layers/0/t/a/0/s/sh", "1")]),
    ("text-selector-triangle", &[(0., 2, 16, [0.875, 0., 0., 0.875]), (0., 17, 16, [0.125, 0., 0., 0.125]), (0., 37, 16, [0.875, 0., 0., 0.875])], &[("layers/0/t/a/0/s/sh", "1")]),
    ("text-selector-round", &[(0., 2, 16, [0.516, 0., 0., 0.516]), (0., 17, 16, [0.01, 0., 0., 0.01]), (0., 37, 16, [0.516, 0., 0., 0.516])], &[("layers/0/t/a/0/s/sh", "1")]),
    ("text-selector-smooth", &[(0., 2, 16, [0.96, 0., 0., 0.96]), (0., 17, 16, [0.04, 0., 0., 0.04]), (0., 37, 16, [0.96, 0., 0., 0.96])], &[("layers/0/t/a/0/s/sh", "1")]),
    ("text-selector-offset", &[(0., 7, 16, RED), (0., 12, 16, CLEAR), (0., 27, 16, CLEAR), (0., 32, 16, RED)], &[("layers/0/t/a/0/s/o/k", "0")]),
    ("text-selector-index", &[(0., 7, 16, RED), (0., 12, 16, CLEAR), (0., 17, 16, CLEAR), (0., 22, 16, RED)], &[("layers/0/t/a/0/s/r", "1")]),
    ("text-selector-amount", &[(0., 2, 16, [0.5, 0., 0., 0.5]), (0., 37, 16, [0.5, 0., 0., 0.5])], &[("layers/0/t/a/0/s/a/k", "100")]),
    ("text-selector-smoothness", &[(0., 17, 16, RED), (0., 22, 16, CLEAR)], &[("layers/0/t/a/0/s/sm/k", "100")]),
    ("text-selector-ease", &[(0., 7, 16, [0.98, 0., 0., 0.98]), (0., 32, 16, [0.02, 0., 0., 0.02])], &[("layers/0/t/a/0/s/xe/k", "0"), ("layers/0/t/a/0/s/ne/k", "0")]),
    ("text-selector-random", &[(0., 2, 16, RED)], &[("layers/0/t/a/0/s/rn", "0")]),
    ("text-selector-without-spaces", &[(0., 2, 6, RED), (0., 12, 6, CLEAR)], &[("layers/0/t/a/0/s/b", "1")]),
    ("text-selector-words", &[(0., 2, 6, CLEAR), (0., 7, 6, CLEAR), (0., 17, 6, RED)], &[("layers/0/t/a/0/s/b", "1")]),
    ("text-selector-lines", &[(0., 2, 6, CLEAR), (0., 7, 6, CLEAR), (0., 2, 17, RED)], &[("layers/0/t/a/0/s/b", "1")]),
    ("text-grouping-word", &[(0., 4, 26, CLEAR), (0., 7, 26, RED), (0., 12, 26, RED)], &[("layers/0/t/m/g", "1")]),
    ("text-grouping-line", &[(0., 6, 26, CLEAR), (0., 10, 26, RED), (0., 20, 26, RED)], &[("layers/0/t/m/g", "1")]),
    ("text-grouping-all", &[(0., 6, 26, CLEAR), (0., 10, 26, RED), (0., 20, 26, RED)], &[("layers/0/t/m/g", "1")]),
    ("text-alignment", &[(0., 4, 26, CLEAR), (0., 8, 16, RED)], &[("layers/0/t/m/a/k", "[0,0]")]),
    ("text-path", &[(0., 5, 12, RED), (0., 15, 12, RED), (0., 25, 12, CLEAR)], &[("layers/0/t/p", "{}")]),
    ("text-path-perpendicular", &[(0., 28, 5, RED), (0., 13, 3, CLEAR)], &[("layers/0/t/p/p/k", "0")]),
    ("text-path-margin", &[(0., 5, 12, CLEAR), (0., 25, 12, RED)], &[("layers/0/t/p/f/k", "0")]),
    ("text-path-reversed", &[(0., 35, 28, RED), (0., 5, 12, CLEAR)], &[("layers/0/t/p/r/k", "0")]),
    ("text-path-force", &[(0., 5, 12, RED), (0., 15, 12, CLEAR), (0., 35, 12, RED)], &[("layers/0/t/p/a/k", "0")]),
    ("text-path-last-margin", &[(0., 5, 12, RED), (0., 25, 12, RED), (0., 35, 12, CLEAR)], &[("layers/0/t/p/l/k", "0")]),
    ("expression-time", &[(20., 25, 20, RED), (20., 5, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-value", &[(0., 25, 20, RED), (0., 5, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-loop-out", &[(15., 20, 20, RED), (15., 35, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-loop-out-pingpong", &[(13., 26, 20, RED), (13., 13, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-loop-out-offset", &[(25., 28, 20, RED), (25., 13, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-loop-out-continue", &[(25., 28, 20, RED), (25., 13, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-loop-in", &[(5., 20, 20, RED), (5., 3, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-loop-out-keys", &[(25., 25, 20, RED), (25., 5, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-loop-out-duration", &[(12., 21, 20, RED), (12., 8, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-value-at-time", &[(10., 20, 20, RED), (10., 35, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-velocity", &[(0., 25, 20, RED), (0., 5, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-key", &[(0., 25, 20, RED), (0., 5, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-nearest-key", &[(2., 20, 20, RED), (8., 38, 20, RED)], &[("layers/0/ks/p/x", "")]),
    ("expression-smooth", &[(0., 8, 20, RED), (0., 2, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-layer", &[(0., 25, 20, RED), (0., 5, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-content", &[(0., 25, 20, RED), (0., 5, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-effect", &[(0., 25, 20, RED), (0., 5, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-ease", &[(5., 20, 20, RED), (5., 5, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-branch", &[(0., 5, 20, RED), (10., 25, 20, RED)], &[("layers/0/ks/p/x", "")]),
    ("expression-function", &[(0., 25, 20, RED), (0., 5, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-loop", &[(0., 25, 20, RED), (0., 5, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-math", &[(0., 25, 20, RED), (0., 5, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-self", &[(0., 25, 20, RED), (0., 5, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-parent-space", &[(0., 25, 20, RED), (0., 5, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-source-rect", &[(0., 25, 20, RED), (0., 5, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-bounce", &[(15., 25, 20, RED), (15., 15, 20, CLEAR)], &[("layers/0/ks/p/x", "")]),
    ("expression-path", &[(0., 35, 20, RED), (0., 5, 20, CLEAR)], &[("layers/0/shapes/0/ks/x", "")]),
    ("expression-create-path", &[(0., 35, 20, RED), (0., 5, 20, CLEAR)], &[("layers/0/shapes/0/ks/x", "")]),
    ("expression-text", &[(0., 15, 20, RED), (10., 15, 20, CLEAR), (10., 5, 20, RED)], &[("layers/0/t/d/x", "")]),
];

/// 1 つの機能の大きさ。
const CELL: u32 = 40;

/// 違う色とみなす、成分の差。
const SLACK: f32 = 0.045;

fn read() -> Value {
    serde_json::from_str(FILE).unwrap()
}

/// 機能ではなく、機能の検査で使う部品の素材。
fn is_part(asset: &Value) -> bool {
    asset["id"].as_str().unwrap().starts_with("part-")
}

/// `(x, y)` から始まる 1 つの機能で、期待と違う画素。
fn wrong(
    at: &[(f64, u32, u32, Color)],
    corner: (u32, u32),
    mut frame: impl FnMut(f64) -> Pixmap,
) -> Vec<String> {
    at.iter()
        .filter_map(|(t, x, y, want)| {
            let p = frame(*t).pixel(corner.0 + x, corner.1 + y).unwrap();
            let got = [p.red(), p.green(), p.blue(), p.alpha()].map(|c| f32::from(c) / 255.);
            let far = got.iter().zip(want).any(|(a, b)| (a - b).abs() > SLACK);
            far.then(|| format!("フレーム {t} の ({x}, {y}): {got:.2?}（期待は {want:.2?}）"))
        })
        .collect()
}

/// 全機能のファイルを 1 回で再生し、どの機能も効いていることを確かめる。
#[test]
fn every_feature_shows_in_the_file() {
    let file = read();
    let animation = Animation::from_json(FILE).unwrap();
    let (width, height) = (animation.width as u32, animation.height as u32);
    let mut frames: HashMap<u64, Pixmap> = HashMap::new();
    let places: HashMap<&str, (u32, u32)> = (file["layers"].as_array().unwrap().iter())
        .map(|l| {
            let p = |n: usize| l["ks"]["p"]["k"][n].as_f64().unwrap() as u32;
            (l["refId"].as_str().unwrap(), (p(0), p(1)))
        })
        .collect();
    let mut failed = Vec::new();
    for (name, at, _) in CASES {
        let wrong = wrong(at, places[name], |t| {
            let draw = || animation.render(t, width, height).unwrap();
            frames.entry(t.to_bits()).or_insert_with(draw).clone()
        });
        failed.extend(wrong.iter().map(|w| format!("{name}: {w}")));
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// 機能を外すと、その機能の検査が落ちる（検査が、機能の効いていない描画を見逃さない）。
#[test]
fn every_check_fails_without_its_feature() {
    let mut failed = Vec::new();
    for (name, at, off) in CASES {
        let mut file = read();
        let assets = file["assets"].as_array_mut().unwrap();
        let own = assets.iter_mut().find(|a| a["id"] == *name).unwrap();
        for (path, value) in *off {
            patch(own, path, value);
        }
        // その機能だけを、合成の全体にして描く
        let layers = own["layers"].take();
        assets.retain(|a| a.get("layers").is_none() || is_part(a));
        file["layers"] = layers;
        (file["w"], file["h"]) = (CELL.into(), CELL.into());
        let animation = match Animation::from_json(&file.to_string()) {
            Ok(animation) => animation,
            Err(e) => {
                failed.push(format!("{name}: 外したファイルを読めない: {e}"));
                continue;
            }
        };
        let wrong = wrong(at, (0, 0), |t| animation.render(t, CELL, CELL).unwrap());
        if wrong.is_empty() {
            failed.push(format!("{name}: 外しても検査が通る"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// `root` の `path` に `value` を入れる。`value` が空なら消す。
fn patch(root: &mut Value, path: &str, value: &str) {
    let (parent, key) = path.rsplit_once('/').unwrap();
    let at = root
        .pointer_mut(&format!("/{parent}"))
        .unwrap_or_else(|| panic!("{path} がない"));
    match at {
        Value::Array(list) => list[key.parse::<usize>().unwrap()] = value.parse().unwrap(),
        Value::Object(map) if value.is_empty() => {
            map.remove(key).unwrap_or_else(|| panic!("{path} がない"));
        }
        Value::Object(map) => {
            map.insert(key.to_owned(), value.parse().unwrap());
        }
        _ => panic!("{path} の親が値"),
    }
}

/// ファイルの機能と検査が、1 つずつ対応する。
#[test]
fn every_feature_in_the_file_has_a_check() {
    let file = read();
    let assets: BTreeSet<&str> = (file["assets"].as_array().unwrap().iter())
        .filter(|a| a["layers"].is_array() && !is_part(a))
        .map(|a| a["id"].as_str().unwrap())
        .collect();
    let placed: BTreeSet<&str> = (file["layers"].as_array().unwrap().iter())
        .map(|l| l["refId"].as_str().unwrap())
        .collect();
    let checked: BTreeSet<&str> = CASES.iter().map(|c| c.0).collect();
    assert_eq!(checked.len(), CASES.len(), "同じ名前の検査がある");
    assert_eq!(assets, checked, "素材と検査が合わない");
    assert_eq!(placed, checked, "並べた機能と検査が合わない");
}

/// Lottie の仕様（lottie-spec と lottie-docs）で選べる値。物の種類、項目の名前、値の並び。
#[rustfmt::skip]
const INVENTORY: &[(&str, &str, &str)] = &[
    ("layer", "ty", r#"[0, 1, 2, 3, 4, 5, 6, 13, 15]"#),
    ("layer", "tt", "[1, 2, 3, 4]"),
    ("layer", "td", "[1]"),
    ("layer", "ao", "[1]"),
    ("layer", "ddd", "[0, 1]"),
    ("layer", "mb", "[true]"),
    ("layer", "hd", "[true]"),
    ("layer", "bm", "[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17]"),
    ("mask", "mode", r#"["n", "a", "s", "i", "l", "d", "f"]"#),
    ("mask", "inv", "[true, false]"),
    ("shape", "ty", r#"["gr", "sh", "el", "rc", "sr", "fl", "st", "gf", "gs", "no", "tr", "tm", "rd", "pb", "zz", "op", "tw", "mm", "rp"]"#),
    ("shape", "hd", "[true]"),
    ("rp", "m", "[1, 2]"),
    ("tm", "m", "[1, 2]"),
    ("mm", "mm", "[1, 2, 3, 4, 5]"),
    ("sr", "sy", "[1, 2]"),
    ("el", "d", "[1, 3]"),
    ("fl", "r", "[1, 2]"),
    ("gf", "t", "[1, 2]"),
    ("st", "lc", "[1, 2, 3]"),
    ("st", "lj", "[1, 2, 3]"),
    ("dash", "n", r#"["d", "g", "o"]"#),
    ("effect", "ty", "[5, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 32, 33, 35]"),
    ("style", "ty", "[0, 1, 2, 3, 4, 5, 6, 7, 8]"),
    ("document", "j", "[0, 1, 2, 3, 4, 5, 6]"),
    ("document", "ca", "[1, 2]"),
    ("alignment", "g", "[1, 2, 3, 4]"),
    ("selector", "b", "[1, 2, 3, 4]"),
    ("selector", "sh", "[1, 2, 3, 4, 5, 6]"),
    ("selector", "r", "[1, 2]"),
    ("selector", "rn", "[0, 1]"),
];

/// 項目があるかどうかで効く機能。物の種類と、項目の名前。
const PROPERTIES: &[(&str, &[&str])] = &[
    (
        "layer",
        &["parent", "tm", "sr", "st", "tp", "ks", "ip", "op"],
    ),
    (
        "transform",
        &["a", "p", "s", "r", "o", "sk", "sa", "rx", "ry", "rz", "or"],
    ),
    ("mask", &["o", "x"]),
    ("st", &["w", "ml", "ml2", "d"]),
    ("gf", &["h", "a"]),
    ("sr", &["pt", "r", "or", "os", "ir", "is"]),
    ("rp", &["c", "o", "tr"]),
    (
        "document",
        &[
            "f", "s", "t", "fc", "sc", "sw", "of", "lh", "tr", "ls", "sz", "ps",
        ],
    ),
    ("path", &["m", "f", "l", "r", "a", "p"]),
    ("selector", &["s", "e", "o", "a", "xe", "ne", "sm"]),
    (
        "animator",
        &[
            "r", "rx", "ry", "sk", "sa", "s", "a", "o", "p", "sw", "sc", "sh", "ss", "sb", "so",
            "fc", "fh", "fs", "fb", "fo", "t", "bl", "ls",
        ],
    ),
    ("property", &["a", "k", "x", "sid"]),
    ("key", &["t", "s", "e", "h", "i", "o", "ti", "to"]),
];

/// ファイルの中の物を、種類ごとに集める。
fn collect<'a>(file: &'a Value) -> HashMap<&'static str, Vec<&'a Value>> {
    fn list(v: &Value) -> impl Iterator<Item = &Value> {
        v.as_array().into_iter().flatten()
    }
    fn shapes<'a>(items: &'a Value, out: &mut HashMap<&'static str, Vec<&'a Value>>) {
        const KINDS: [&str; 10] = ["rp", "tm", "mm", "sr", "el", "fl", "gf", "st", "gs", "tr"];
        for item in list(items) {
            out.entry("shape").or_default().push(item);
            if let Some(kind) = KINDS.iter().find(|k| item["ty"] == **k) {
                let kind = if *kind == "tr" { "transform" } else { kind };
                out.entry(kind).or_default().push(item);
            }
            out.entry("dash").or_default().extend(list(&item["d"]));
            shapes(&item["it"], out);
        }
    }
    /// 時間で変わる値と、そのキーフレーム。
    fn properties<'a>(v: &'a Value, out: &mut HashMap<&'static str, Vec<&'a Value>>) {
        match v {
            Value::Object(o) => {
                if o.contains_key("k") {
                    out.entry("property").or_default().push(v);
                    let keys = list(&v["k"]).filter(|k| k.is_object());
                    out.entry("key").or_default().extend(keys);
                }
                o.values().for_each(|v| properties(v, out));
            }
            Value::Array(list) => list.iter().for_each(|v| properties(v, out)),
            _ => {}
        }
    }
    let mut out = HashMap::new();
    properties(&file["assets"], &mut out);
    for layer in list(&file["assets"]).flat_map(|a| list(&a["layers"])) {
        let mut put = |kind, items: Vec<&'a Value>| {
            out.entry(kind).or_insert_with(Vec::new).extend(items);
        };
        put("layer", vec![layer]);
        put("transform", vec![&layer["ks"]]);
        put("mask", list(&layer["masksProperties"]).collect());
        put("effect", list(&layer["ef"]).collect());
        put("style", list(&layer["sy"]).collect());
        let text = &layer["t"];
        put("document", list(&text["d"]["k"]).map(|k| &k["s"]).collect());
        put("alignment", vec![&text["m"]]);
        put("path", vec![&text["p"]]);
        put("selector", list(&text["a"]).map(|a| &a["s"]).collect());
        put("animator", list(&text["a"]).map(|a| &a["a"]).collect());
        shapes(&layer["shapes"], &mut out);
    }
    out
}

/// 仕様で選べる値と項目が、どれもファイルのどこかで使われている（検査のない機能を見つける）。
#[test]
fn the_file_covers_the_specification() {
    let file = read();
    let found = collect(&file);
    let of = |kind: &str| found.get(kind).map_or(&[][..], Vec::as_slice);
    let mut missing = Vec::new();
    for (kind, name, values) in INVENTORY {
        let values: Vec<Value> = serde_json::from_str(values).unwrap();
        for value in values {
            if !of(kind).iter().any(|v| v[*name] == value) {
                missing.push(format!("{kind} の {name} = {value}"));
            }
        }
    }
    for (kind, names) in PROPERTIES {
        for name in *names {
            if !of(kind).iter().any(|v| v.get(*name).is_some()) {
                missing.push(format!("{kind} の {name}"));
            }
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

/// 描けない機能は、読み込むときに断る（黙って描画を崩さない）。
#[test]
fn unsupported_features_are_rejected() {
    let effect =
        |ty: i64, name: &str| json!({"ty": 3, "ks": {}, "ef": [{"ty": ty, "mn": name, "ef": []}]});
    let expression = |code: &str| json!({"ty": 3, "ks": {"r": {"k": 0, "x": code}}});
    let text = |animators: Value| {
        json!({"ty": 5, "ks": {}, "t": {
            "a": animators, "m": {}, "d": {"k": [{"t": 0, "s": {"t": "あ", "f": "F", "s": 10}}]}
        }})
    };
    for (why, layer) in [
        (
            "メッシュワープ（形が書き出されない）",
            effect(31, "ADBE MESH WARP"),
        ),
        (
            "パペット（形が書き出されない）",
            effect(34, "ADBE FreePin3"),
        ),
        ("種類の番号のないエフェクト", effect(5, "ADBE Glo2")),
        ("映像などの層", json!({"ty": 9, "ks": {}})),
        (
            "知らないシェイプ",
            json!({"ty": 4, "ks": {}, "shapes": [{"ty": "xx"}]}),
        ),
        ("知らない重ね方", json!({"ty": 3, "ks": {}, "bm": 99})),
        (
            "外のファイルの画像",
            json!({"ty": 2, "ks": {}, "refId": "outside"}),
        ),
        ("形のない文字", text(json!([]))),
        ("範囲を選ぶ式", text(json!([{"s": {"t": 1}, "a": {}}]))),
        ("読めない構文", expression("class A {}")),
        ("知らない関数", expression("$bm_rt = fetch('x');")),
        (
            "参照先のない式",
            expression("$bm_rt = thisComp.layer('none').index;"),
        ),
        ("終わらない式", expression("while (true) {}")),
        (
            "終わらない再帰",
            expression("function f() { return f(); } $bm_rt = f();"),
        ),
    ] {
        let file = json!({
            "w": 10, "h": 10, "fr": 60, "ip": 0, "op": 10, "layers": [layer],
            "assets": [{"id": "outside", "w": 1, "h": 1, "u": "images/", "p": "a.png", "e": 0}],
            "fonts": {"list": [{"fName": "F", "fFamily": "F", "fStyle": ""}]},
        });
        let read = Animation::from_json(&file.to_string());
        assert!(
            matches!(read, Err(Error::Unsupported(_))),
            "{why}: {read:?}"
        );
    }
}

/// 外のファイルの画像は、呼び出し側が中身を渡せば描ける。
#[test]
fn outside_images_are_loaded_by_the_caller() {
    let file = read();
    let embedded = (file["assets"].as_array().unwrap().iter()).find(|a| a["id"] == "image");
    let embedded = embedded.unwrap()["p"].as_str().unwrap().to_owned();
    let json = json!({
        "w": 40, "h": 40, "fr": 60, "ip": 0, "op": 10,
        "layers": [{"ty": 2, "ks": {}, "refId": "a"}],
        "assets": [{"id": "a", "w": 40, "h": 40, "u": "images/", "p": "a.png", "e": 0}],
    });
    let png = decode(embedded.split_once(',').unwrap().1);
    let animation = Animation::from_json_with(&json.to_string(), &|wanted| {
        assert_eq!(wanted, Resource::Image("images/a.png"));
        Some(png.clone())
    });
    let at = [(0., 5, 5, RED), (0., 35, 5, GREEN), (0., 5, 35, BLUE)];
    let animation = animation.unwrap();
    let wrong = wrong(&at, (0, 0), |t| animation.render(t, 40, 40).unwrap());
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// base64 を戻す。
fn decode(text: &str) -> Vec<u8> {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bits: Vec<u32> = (text.bytes().filter(|c| *c != b'='))
        .map(|c| LETTERS.iter().position(|l| *l == c).unwrap() as u32)
        .collect();
    let mut out = Vec::new();
    for four in bits.chunks(4) {
        let all = (four.iter()).fold(0, |all, b| all << 6 | b) << (6 * (4 - four.len()));
        out.extend(all.to_be_bytes()[1..four.len()].iter());
    }
    out
}

/// 古い書き出し元の、色が 0〜255 で、パスを閉じるかどうかが外に書かれたファイルも読む。
#[test]
fn old_files_are_upgraded() {
    let json = json!({
        "v": "4.1.0", "w": 40, "h": 40, "fr": 60, "ip": 0, "op": 10,
        "layers": [{"ty": 4, "ks": {}, "shapes": [
            {"ty": "sh", "closed": true, "ks": {"k": {
                "v": [[0, 0], [40, 0], [40, 40], [0, 40]], "i": [[0, 0], [0, 0], [0, 0], [0, 0]],
                "o": [[0, 0], [0, 0], [0, 0], [0, 0]]
            }}},
            {"ty": "st", "lc": 1, "c": {"k": [255, 0, 0, 255]}, "o": {"k": 100}, "w": {"k": 10}},
        ]}],
    });
    let animation = Animation::from_json(&json.to_string()).unwrap();
    let at = [(0., 2, 20, RED), (0., 20, 20, CLEAR)];
    let wrong = wrong(&at, (0, 0), |t| animation.render(t, 40, 40).unwrap());
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// 乱数を使う式は、同じフレームなら毎回同じ値になり、振れ幅を超えない。
#[test]
fn random_expressions_are_repeatable() {
    let json = json!({
        "w": 40, "h": 40, "fr": 60, "ip": 0, "op": 60,
        "layers": [{"ty": 1, "sw": 10, "sh": 40, "sc": "#ff0000", "ks": {
            "p": {"k": [15, 0, 0], "x": "$bm_rt = wiggle(5, 10);"}
        }}],
    });
    let left = |frame: f64| {
        let animation = Animation::from_json(&json.to_string()).unwrap();
        let pixmap = animation.render(frame, 40, 40).unwrap();
        (0..40).find(|x| pixmap.pixel(*x, 20).unwrap().alpha() > 127)
    };
    let all: Vec<Option<u32>> = (0..12).map(|n| left(f64::from(n) * 5.)).collect();
    assert_eq!(all[3], left(15.));
    assert!(
        all.iter().all(|x| x.is_some_and(|x| (4..=26).contains(&x))),
        "{all:?}"
    );
    assert!(all.windows(2).any(|w| w[0] != w[1]), "{all:?}");
}

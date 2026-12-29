use std::hash::{Hash, Hasher};
use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// PANTHER: the variation axes to set on a variable font, as (tag, value) pairs like `("opsz", 32.0)`. Axes left out keep
/// the font's default, and `wght` follows [`crate::FontWeight`] unless it is given here. Static fonts ignore this.
#[derive(Default, Clone, PartialEq, Debug, Deserialize, Serialize, JsonSchema)]
pub struct FontVariations(pub Arc<Vec<(String, f32)>>);

impl Eq for FontVariations {}

impl Hash for FontVariations {
    fn hash<H: Hasher>(&self, state: &mut H) {
        for (tag, value) in self.0.iter() {
            tag.hash(state);
            value.to_bits().hash(state);
        }
    }
}

impl FontVariations {
    /// Set these axes.
    pub fn new(axes: &[(&str, f32)]) -> Self {
        Self(Arc::new(
            axes.iter()
                .map(|(tag, value)| (tag.to_string(), *value))
                .collect(),
        ))
    }

    /// The axes for a font drawn at `weight`: the ones set here, and `wght` from `weight` unless it is among them. Tags that
    /// are not 4 bytes long are skipped.
    pub fn axes(&self, weight: crate::FontWeight) -> Vec<([u8; 4], f32)> {
        let mut axes: Vec<_> = (self.0.iter())
            .filter_map(|(tag, value)| Some((tag.as_bytes().try_into().ok()?, *value)))
            .collect();
        if axes.iter().all(|(tag, _)| tag != b"wght") {
            axes.push((*b"wght", weight.0));
        }
        axes
    }
}

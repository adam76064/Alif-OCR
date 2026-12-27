//! How a page picture is made from its scan. The scan itself is never changed, so that everything can be corrected
//! by hand later.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shape {
    /// Quarter turns to the right. The rest is counted on the turned scan.
    pub turn: u8,
    /// The left and the right side of the page, as shares of the width of the scan. Facing pages share one scan.
    pub part: (f32, f32),
    /// Quarter turns to the right of this part alone, so that one of two facing pages can be turned.
    pub part_turn: u8,
    /// Make a curved page flat, as photos of thick books need.
    pub flat: bool,
    /// Degrees that lines go down towards the right. `None` is found out when the page is drawn.
    pub tilt: Option<f32>,
    /// Left, top, right and bottom of what is kept, as shares of the page once it is straight. `None` is found out.
    pub crop: Option<[f32; 4]>,
    /// Paint out dark scan edges.
    pub edges: bool,
    pub whiten: bool,
    pub specks: bool,
    pub black_white: bool,
}

/// The whole scan as it is.
impl Default for Shape {
    fn default() -> Self {
        Self {
            turn: 0,
            part: (0.0, 1.0),
            part_turn: 0,
            flat: false,
            tilt: Some(0.0),
            crop: Some([0.0, 0.0, 1.0, 1.0]),
            edges: false,
            whiten: false,
            specks: false,
            black_white: false,
        }
    }
}

impl Shape {
    /// The same without what only changes the look of the paper. Text is read from this, as the reading models know
    /// paper better than a cleaned page.
    pub fn untouched_paper(self) -> Self {
        Self { whiten: false, specks: false, black_white: false, ..self }
    }

    /// Whether text read on one page also stands in its place on the other.
    pub fn same_place(&self, other: &Shape) -> bool {
        self.untouched_paper() == other.untouched_paper()
    }

    /// Whether this is the whole scan and not one of two facing pages on it.
    pub fn is_whole(&self) -> bool {
        self.part == (0.0, 1.0)
    }

    /// The same page a quarter turn further to the right. What was cut and straightened is found out again.
    pub fn turned(self) -> Self {
        let (turn, part_turn) =
            if self.is_whole() { (self.turn + 1, self.part_turn) } else { (self.turn, self.part_turn + 1) };
        let plain = Self::default();
        let tilt = self.tilt.filter(|_| self.tilt == plain.tilt);
        let crop = self.crop.filter(|_| self.crop == plain.crop);
        Self { turn: turn % 4, part_turn: part_turn % 4, tilt, crop, ..self }
    }

    pub(crate) fn parse(text: &str) -> Self {
        serde_json::from_str(text).unwrap_or_default()
    }

    pub(crate) fn text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

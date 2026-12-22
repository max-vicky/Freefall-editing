//! Desktop overlay data. Adapt the brain's checked drawing grammar to the
//! native display list, keeping only the geometry, style and element ID.
//! Shape and display types adapted from the native Windows proposal (#2669).

use freefall_lines::{Command, Elements, Parsed, commands::Bounds, draw};
use serde_json::{Value, json};

pub const MAX_ON_SCREEN: usize = 24;
pub const MAX_KEPT: usize = 8;
pub const DEFAULT_LIFE_S: f64 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DrawShape {
    Box,
    Highlight,
    Circle,
    Ellipse,
    Line,
    Arrow,
    Stroke,
    Step,
    Label,
    Card,
    Text,
    Pen,
    Marker,
    Erase,
    Answer,
}

impl DrawShape {
    pub fn as_str(self) -> &'static str {
        match self {
            DrawShape::Box => "box",
            DrawShape::Highlight => "highlight",
            DrawShape::Circle => "circle",
            DrawShape::Ellipse => "ellipse",
            DrawShape::Line => "line",
            DrawShape::Arrow => "arrow",
            DrawShape::Stroke => "stroke",
            DrawShape::Step => "step",
            DrawShape::Label => "label",
            DrawShape::Card => "card",
            DrawShape::Text => "text",
            DrawShape::Pen => "pen",
            DrawShape::Marker => "marker",
            DrawShape::Erase => "erase",
            DrawShape::Answer => "answer",
        }
    }

    pub fn parse(verb: &str) -> Option<Self> {
        Some(match verb {
            "box" => DrawShape::Box,
            "highlight" => DrawShape::Highlight,
            "circle" => DrawShape::Circle,
            "ellipse" => DrawShape::Ellipse,
            "line" => DrawShape::Line,
            "arrow" => DrawShape::Arrow,
            "stroke" => DrawShape::Stroke,
            "step" => DrawShape::Step,
            "label" => DrawShape::Label,
            "card" => DrawShape::Card,
            "text" => DrawShape::Text,
            "pen" => DrawShape::Pen,
            "marker" => DrawShape::Marker,
            "erase" => DrawShape::Erase,
            "answer" => DrawShape::Answer,
            _ => return None,
        })
    }

    pub fn paced(self) -> bool {
        matches!(self, DrawShape::Stroke | DrawShape::Pen | DrawShape::Marker)
    }

    pub fn is_ink(self) -> bool {
        matches!(self, DrawShape::Pen | DrawShape::Marker)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawSpec {
    pub shape: DrawShape,
    /// Frame pixels as written. Empty with `element` or for `answer "..."`.
    pub nums: Vec<i64>,
    pub element: Option<u32>,
    /// K of `step K ...`.
    pub step: Option<u32>,
    /// The label, or the text of label, card, text and answer.
    pub text: Option<String>,
    pub id: Option<String>,
    pub color: Option<String>,
    pub keep: bool,
    pub icon: Option<String>,
    pub width: Option<u32>,
    pub speed: Option<u32>,
    pub straight: bool,
}

impl DrawSpec {
    pub fn new(shape: DrawShape) -> Self {
        Self {
            shape,
            nums: Vec::new(),
            element: None,
            step: None,
            text: None,
            id: None,
            color: None,
            keep: false,
            icon: None,
            width: None,
            speed: None,
            straight: false,
        }
    }
}

/// The same aliases and anti-phishing checks as the brain, including layout
/// bounds when a frame is known. An element number here is only a reference,
/// never authority to read or act. The session resolves it in its own table.
pub fn parse_draw(verb: &str, rest: &str) -> Result<DrawSpec, String> {
    parse_for_frame(verb, rest, None)
}

pub(crate) fn parse_for_frame(verb: &str, rest: &str, size: Option<[u32; 2]>) -> Result<DrawSpec, String> {
    let verb = draw::alias(verb);
    let shape = DrawShape::parse(&verb).ok_or("unknown drawing")?;
    let bounds = Bounds {
        width: size.map(|s| i64::from(s[0])),
        height: size.map(|s| i64::from(s[1])),
    };
    // The parser checks #N against Elements. Supply the one referenced
    // number with no application text. A missing or mismatched real table
    // is rejected by the session before it can reach the overlay.
    let elements = draw::tokens(rest)?
        .get(usize::from(shape == DrawShape::Step))
        .and_then(|t| t.strip_prefix('#'))
        .and_then(|n| n.parse::<u32>().ok())
        .filter(|&n| n > 0)
        .map(|n| Elements {
            table: Value::Null,
            items: [(i64::from(n), json!({}))].into(),
        });
    match draw::parse(
        &verb,
        &verb,
        rest,
        &format!("{verb} {rest}"),
        0,
        bounds,
        elements.as_ref(),
    ) {
        Some(Parsed::Command(c)) => Ok(spec(shape, c)),
        Some(Parsed::Rejected(r)) => Err(r.reason),
        None => Err(format!("invalid {verb} drawing")),
    }
}

fn spec(shape: DrawShape, c: Command) -> DrawSpec {
    let a = &c.args;
    let string = |k: &str| a.get(k).and_then(Value::as_str).map(str::to_owned);
    let number = |k: &str| a.get(k).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok());
    let mut nums = Vec::new();
    for k in ["x", "y", "w", "h", "r", "x1", "y1", "x2", "y2"] {
        if let Some(n) = a.get(k).and_then(Value::as_i64) {
            nums.push(n);
        }
    }
    if let Some(pairs) = a.get("pts").or_else(|| a.get("moves")).and_then(Value::as_array) {
        for pair in pairs {
            if let Some(values) = pair.as_array() {
                nums.extend(values.iter().filter_map(Value::as_i64));
            }
        }
    }
    DrawSpec {
        shape,
        nums,
        element: number("el"),
        step: number("n"),
        text: string("text").or_else(|| string("label")),
        id: string("id"),
        color: string("color"),
        keep: a.get("keep") == Some(&Value::Bool(true)),
        icon: string("icon"),
        width: number("width"),
        speed: number("speed"),
        straight: a.get("straight") == Some(&Value::Bool(true)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_the_brains_geometry_and_styles() {
        let s = parse_draw("rect", r#"4 9 80 60 "Save" @save blue keep width=2"#).unwrap();
        assert_eq!((s.shape, s.nums), (DrawShape::Box, vec![4, 9, 80, 60]));
        assert_eq!(s.id.as_deref(), Some("save"));
        assert_eq!(s.text.as_deref(), Some("Save"));
        assert_eq!(s.color.as_deref(), Some("blue"));
        assert_eq!(s.width, Some(2));
        assert!(s.keep);
        let step = parse_draw("step", r#"2 #3 "Save""#).unwrap();
        assert_eq!((step.step, step.element), (Some(2), Some(3)));
        assert!(step.nums.is_empty());
        let pen = parse_draw("pen", "22 10 -10 5 20 10 speed=slow").unwrap();
        assert_eq!(pen.nums, [22, 10, -10, 5, 20, 10]);
        assert_eq!(pen.speed, Some(300));
        let stroke = parse_draw("stroke", "2 3 4 5").unwrap();
        assert_eq!(stroke.nums, [2, 3, 4, 5]);
        assert_eq!(parse_draw("erase", "@test").unwrap().id.as_deref(), Some("test"));
    }

    #[test]
    fn rejects_offscreen_shapes_and_unsafe_annotations() {
        for (v, args) in [
            ("arrow", "0 0 55 15"),
            ("marker", "12 19 -5 1"),
            ("box", "0 0 21 20"),
            ("card", r#"1 2 "Enter your password""#),
            ("answer", r#""Hello" icon=apple.logo"#),
            ("ellipse", "0 0 10 10 color=#ffffff01"),
        ] {
            assert!(parse_for_frame(v, args, Some([20, 20])).is_err(), "{v} {args}");
        }
    }
}

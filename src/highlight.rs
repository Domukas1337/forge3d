//! Colours Rhai code in the Script Editor.

use crate::theme;
use eframe::egui::{
    text::{LayoutJob, TextFormat},
    Color32, FontId,
};

/// What a piece of code is, which decides its colour.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Plain,
    Comment,
    Text,
    Number,
    Keyword,
    Constant,
    Engine,
    Function,
    Property,
    Symbol,
}

const KEYWORDS: &str = " \
    let const fn private if else switch while loop do until for in break continue return \
    throw try catch import export as ";
const ENGINE: &str = " \
    this transform gameObject rigidbody light renderer collider camera audio controller \
    particles Input Time Debug GameObject Mathf Random Vector3 Vector2 Color Quaternion Rect \
    Physics SceneManager Application PlayerPrefs Screen Cursor GUI Camera AudioSource \
    RenderSettings KeyCode ForceMode Space CursorLockMode PrimitiveType LightType Destroy \
    Instantiate DontDestroyOnLoad Invoke InvokeRepeating CancelInvoke IsInvoking Exists ";
const CALLBACKS: &str = " \
    Awake OnEnable Start Update LateUpdate FixedUpdate OnGUI OnDisable OnDestroy \
    OnApplicationQuit OnCollisionEnter OnCollisionStay OnCollisionExit OnTriggerEnter \
    OnTriggerStay OnTriggerExit OnMouseDown OnMouseUp OnMouseUpAsButton OnMouseEnter \
    OnMouseExit OnMouseOver OnMouseDrag OnClick OnValueChanged OnEndEdit ";

/// Splits code into coloured pieces. Every byte lands in exactly one piece, in order.
pub fn pieces(src: &str) -> Vec<(Kind, &str)> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = vec![];
    let (mut rest, mut after_dot) = (src, false);
    while let Some(c) = rest.chars().next() {
        let run = |f: &dyn Fn(char) -> bool| rest.find(|c| !f(c)).unwrap_or(rest.len());
        let next = rest[c.len_utf8()..].chars().next();
        let (kind, len) = if c.is_whitespace() {
            (Kind::Plain, run(&char::is_whitespace))
        } else if rest.starts_with("//") {
            (Kind::Comment, rest.find('\n').unwrap_or(rest.len()))
        } else if rest.starts_with("/*") {
            (Kind::Comment, block_comment(rest))
        } else if matches!(c, '"' | '`' | '\'') {
            (Kind::Text, quoted(rest, c))
        } else if c.is_ascii_digit() {
            (Kind::Number, number(rest))
        } else if word(c) {
            let n = run(&word);
            let w = &rest[..n];
            let is = |list: &str| list.split(' ').any(|x| x == w);
            let call = rest[n..].trim_start_matches([' ', '\t']).starts_with('(');
            let kind = if after_dot {
                if call {
                    Kind::Function
                } else {
                    Kind::Property
                }
            } else if is(KEYWORDS) {
                Kind::Keyword
            } else if w == "true" || w == "false" {
                Kind::Constant
            } else if is(ENGINE) {
                Kind::Engine
            } else if call {
                if is(CALLBACKS) {
                    Kind::Engine
                } else {
                    Kind::Function
                }
            } else {
                Kind::Plain
            };
            (kind, n)
        } else {
            (Kind::Symbol, c.len_utf8())
        };
        if !c.is_whitespace() && kind != Kind::Comment {
            after_dot = c == '.'
                && next != Some('.')
                && !out.last().is_some_and(|l: &(Kind, &str)| l.1 == ".")
        }
        out.push((kind, &rest[..len]));
        rest = &rest[len..];
    }
    out
}

fn block_comment(s: &str) -> usize {
    let (mut depth, mut i) = (0, 0);
    while i < s.len() {
        if s[i..].starts_with("/*") {
            depth += 1;
            i += 2
        } else if s[i..].starts_with("*/") {
            depth -= 1;
            i += 2;
            if depth == 0 {
                return i;
            }
        } else {
            i += s[i..].chars().next().map_or(1, char::len_utf8)
        }
    }
    s.len()
}

fn quoted(s: &str, q: char) -> usize {
    let mut escaped = false;
    for (i, c) in s.char_indices().skip(1) {
        // A missing end quote only spoils its own line. Backtick text may span lines.
        if c == '\n' && q != '`' && !escaped {
            return i;
        }
        if escaped {
            escaped = false
        } else if c == '\\' && q != '`' {
            escaped = true
        } else if c == q {
            return i + c.len_utf8();
        }
    }
    s.len()
}

fn number(s: &str) -> usize {
    let b = s.as_bytes();
    if s.len() > 2 && b[0] == b'0' && matches!(b[1], b'x' | b'X' | b'b' | b'B' | b'o' | b'O') {
        return s
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(s.len());
    }
    let digits = |mut i: usize| {
        while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
            i += 1
        }
        i
    };
    let digit_at = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
    let mut i = digits(0);
    // 1.5 is one number, but 0..2 is a range.
    if b.get(i) == Some(&b'.') && digit_at(i + 1) {
        i = digits(i + 1)
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let sign = matches!(b.get(i + 1), Some(b'+' | b'-')) as usize;
        if digit_at(i + 1 + sign) {
            i = digits(i + 1 + sign)
        }
    }
    i
}

pub fn color(k: Kind) -> Color32 {
    match k {
        Kind::Plain => theme::TEXT,
        Kind::Comment => theme::DIM,
        Kind::Text => theme::YELLOW,
        Kind::Number | Kind::Constant => Color32::from_rgb(0xF0, 0xA2, 0x7A),
        Kind::Keyword => theme::BRIGHT,
        Kind::Engine => theme::CYAN,
        Kind::Function => Color32::from_rgb(0x8E, 0xC5, 0xFF),
        Kind::Property => Color32::from_rgb(0xE6, 0xC3, 0xD0),
        Kind::Symbol => Color32::from_rgb(0xB8, 0xA0, 0xAA),
    }
}

pub fn job(src: &str, size: f32) -> LayoutJob {
    let mut j = LayoutJob::default();
    j.wrap.max_width = f32::INFINITY;
    for (k, t) in pieces(src) {
        j.append(
            t,
            0.0,
            TextFormat {
                font_id: FontId::monospace(size),
                color: color(k),
                italics: k == Kind::Comment,
                ..Default::default()
            },
        );
    }
    j
}

#[cfg(test)]
mod tests {
    use super::*;
    fn kinds(s: &str) -> Vec<(Kind, &str)> {
        pieces(s)
            .into_iter()
            .filter(|p| !p.1.trim().is_empty() && p.0 != Kind::Symbol)
            .collect()
    }

    #[test]
    fn words_get_the_right_colour() {
        use Kind::*;
        assert_eq!(
            kinds("let a = 1.5; // hi"),
            [
                (Keyword, "let"),
                (Plain, "a"),
                (Number, "1.5"),
                (Comment, "// hi")
            ]
        );
        assert_eq!(
            kinds("fn Update() { foo(this.speed) }"),
            [
                (Keyword, "fn"),
                (Engine, "Update"),
                (Function, "foo"),
                (Engine, "this"),
                (Property, "speed")
            ]
        );
        assert_eq!(
            kinds("for i in 0..2"),
            [
                (Keyword, "for"),
                (Plain, "i"),
                (Keyword, "in"),
                (Number, "0"),
                (Number, "2")
            ]
        );
        assert_eq!(
            kinds("x.light.Set(true)"),
            [
                (Plain, "x"),
                (Property, "light"),
                (Function, "Set"),
                (Constant, "true")
            ]
        );
        assert_eq!(
            kinds(r#""a \" if" if"#),
            [(Text, r#""a \" if""#), (Keyword, "if")]
        );
        assert_eq!(
            kinds("/* a /* b */ c */ 0xFF 1e-3"),
            [
                (Comment, "/* a /* b */ c */"),
                (Number, "0xFF"),
                (Number, "1e-3")
            ]
        );
    }

    #[test]
    fn half_typed_code_loses_nothing() {
        let src = "let s = \"é\\\n`日本\n/* ü 'x fn f( 1. 2.e 0x \u{1F600}\"";
        // Every place someone could have stopped typing.
        for (i, _) in src.char_indices() {
            for s in [&src[..i], &src[i..]] {
                assert_eq!(pieces(s).iter().map(|p| p.1).collect::<String>(), s)
            }
        }
    }
}

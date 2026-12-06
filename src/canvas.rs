//! The UI, like Unity's: lays out Canvas and RectTransform, draws Image, Text and the controls,
//! and handles clicking, dragging and typing for Button, Toggle, Slider and Input Field.
use crate::{
    scene::*,
    script::{Draw, Input},
};
use glam::*;

/// A UI element on the screen. Rects are x, y, width, height in screen points, y going down.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub id: Id,
    pub rect: Vec4,
    /// The parent's rect, which the anchors are fractions of.
    pub parent: Vec4,
    /// Screen points per UI unit.
    pub scale: f32,
    pub canvas: bool,
}

/// How many screen points one UI unit is on this canvas.
pub fn scale_factor(c: &Canvas, screen: Vec2) -> f32 {
    match c.scale_mode {
        ScaleMode::ConstantPixelSize => c.scale.max(0.01),
        ScaleMode::ScaleWithScreenSize => {
            let r = c.reference.max(Vec2::ONE);
            // Unity mixes the two ratios on a log scale, so 2x wide and 0.5x tall averages to 1.
            let (w, h) = (
                (screen.x / r.x).max(1e-4).log2(),
                (screen.y / r.y).max(1e-4).log2(),
            );
            2f32.powf(w + (h - w) * c.match_height.clamp(0.0, 1.0))
        }
    }
}

/// Where a RectTransform puts its element inside a parent rect (min and size, y going up).
pub fn place(parent_min: Vec2, parent_size: Vec2, r: &RectTransform) -> (Vec2, Vec2) {
    let a = parent_min + parent_size * r.anchor_min;
    let b = parent_min + parent_size * r.anchor_max;
    let size = b - a + r.size;
    let pivot_at = a + (b - a) * r.pivot + r.position;
    (pivot_at - size * r.pivot, size)
}

/// Every UI element that shows, in drawing order: canvases by sort order, then the hierarchy top to bottom.
pub fn layout(scene: &Scene, screen: Vec2) -> Vec<Placed> {
    let mut canvases: Vec<(i32, usize, Id)> = vec![];
    let mut order = 0;
    let mut stack: Vec<Id> = scene.roots.iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        let Some(o) = scene.get(id).filter(|o| o.active) else {
            continue;
        };
        if let Some(c) = o.canvas() {
            canvases.push((c.sort_order, order, id));
            order += 1;
            continue;
        }
        stack.extend(o.children.iter().rev());
    }
    canvases.sort();
    let mut out = vec![];
    for (_, _, id) in canvases {
        let c = scene.get(id).and_then(|o| o.canvas()).unwrap();
        let s = scale_factor(c, screen);
        let units = screen / s;
        let whole = vec4(0.0, 0.0, screen.x, screen.y);
        out.push(Placed {
            id,
            rect: whole,
            parent: whole,
            scale: s,
            canvas: true,
        });
        add_children(scene, id, Vec2::ZERO, units, s, units.y, &mut out);
    }
    out
}
fn add_children(
    scene: &Scene,
    id: Id,
    min: Vec2,
    size: Vec2,
    s: f32,
    top: f32,
    out: &mut Vec<Placed>,
) {
    let to_screen = |min: Vec2, size: Vec2| {
        vec4(
            min.x * s,
            (top - min.y - size.y) * s,
            size.x * s,
            size.y * s,
        )
    };
    for &child in &scene.get(id).map_or(vec![], |o| o.children.clone()) {
        let Some(o) = scene.get(child).filter(|o| o.active) else {
            continue;
        };
        // Without a RectTransform an object just fills its parent.
        let (cmin, csize) = match o.rect() {
            Some(r) => place(min, size, r),
            None => (min, size),
        };
        out.push(Placed {
            id: child,
            rect: to_screen(cmin, csize),
            parent: to_screen(min, size),
            scale: s,
            canvas: o.canvas().is_some(),
        });
        add_children(scene, child, cmin, csize, s, top, out);
    }
}

pub fn contains(r: Vec4, p: Vec2) -> bool {
    p.x >= r.x && p.y >= r.y && p.x <= r.x + r.z && p.y <= r.y + r.w
}

fn mul(a: [f32; 3], b: [f32; 3]) -> Vec3 {
    Vec3::from(a) * Vec3::from(b)
}
fn inset(r: Vec4, x: f32, y: f32) -> Vec4 {
    vec4(
        r.x + x,
        r.y + y,
        (r.z - 2.0 * x).max(0.0),
        (r.w - 2.0 * y).max(0.0),
    )
}
/// Controls light up a little under the pointer and fade when they can't be used.
fn shade(c: [f32; 3], hovered: bool, interactable: bool) -> (Vec3, f32) {
    let c = Vec3::from(c);
    if !interactable {
        (c * 0.6, 0.5)
    } else if hovered {
        (c * 0.85 + Vec3::splat(0.15), 1.0)
    } else {
        (c, 1.0)
    }
}

/// What the UI looks like, ready for `game::draw_gui`.
pub fn draws(scene: &Scene, placed: &[Placed]) -> Vec<Draw> {
    let mut out = vec![];
    for p in placed {
        let Some(o) = scene.get(p.id) else { continue };
        let r = p.rect;
        let (tint, fade) = o.button().map_or(([1.0; 3], 1.0), |b| b.tint());
        if let Some(i) = o.image() {
            match &i.texture {
                Some(t) => out.push(Draw::Image(
                    r,
                    t.clone(),
                    mul(i.color, tint),
                    i.alpha * fade,
                )),
                None => out.push(Draw::Fill(r, mul(i.color, tint), i.alpha * fade)),
            }
        }
        if let Some(t) = o.text() {
            let align = match t.align {
                TextAlign::Left => 'l',
                TextAlign::Center => 'c',
                TextAlign::Right => 'r',
            };
            out.push(Draw::Text {
                at: r,
                text: t.text.clone(),
                size: (t.size * p.scale).max(1.0),
                color: t.color.into(),
                align,
            });
        }
        if let Some(sl) = o.slider() {
            // A thin bar, filled up to the value, with a handle on top.
            let t = slider_fraction(sl);
            let bar = vec4(r.x, r.y + r.w * 0.35, r.z, r.w * 0.3);
            let handle_w = r.w.min(r.z);
            let (handle, alpha) = shade(sl.handle, sl.hovered || sl.held, sl.interactable);
            out.push(Draw::Fill(bar, sl.background.into(), alpha));
            out.push(Draw::Fill(
                vec4(bar.x, bar.y, bar.z * t, bar.w),
                sl.fill.into(),
                alpha,
            ));
            out.push(Draw::Fill(
                vec4(r.x + (r.z - handle_w) * t, r.y, handle_w, r.w),
                handle,
                alpha,
            ));
        }
        if let Some(tg) = o.toggle() {
            // A square box at the left; the label is a separate Text.
            let side = r.w.min(r.z);
            let bx = vec4(r.x, r.y + (r.w - side) * 0.5, side, side);
            let (col, alpha) = shade(tg.box_color, tg.hovered, tg.interactable);
            out.push(Draw::Fill(bx, col, alpha));
            if tg.is_on {
                out.push(Draw::Fill(
                    inset(bx, side * 0.25, side * 0.25),
                    tg.check_color.into(),
                    alpha,
                ))
            }
        }
        if let Some(f) = o.input_field() {
            let pad = 10.0 * p.scale;
            let size = (f.size * p.scale).max(1.0);
            let at = inset(r, pad, 0.0);
            let shown = if f.password {
                "*".repeat(f.text.chars().count())
            } else {
                f.text.clone()
            };
            if shown.is_empty() && !f.focused {
                let faded = Vec3::from(f.color) * 0.5 + Vec3::splat(0.25);
                out.push(Draw::Text {
                    at,
                    text: f.placeholder.clone(),
                    size,
                    color: faded,
                    align: 'l',
                });
            } else {
                let caret = if f.focused { "|" } else { "" };
                out.push(Draw::Text {
                    at,
                    text: format!("{shown}{caret}"),
                    size,
                    color: f.color.into(),
                    align: 'l',
                });
            }
            if f.focused {
                out.push(Draw::Frame(r, Vec3::new(0.3, 0.5, 1.0)))
            }
        }
    }
    out
}
fn slider_fraction(s: &UiSlider) -> f32 {
    if s.max == s.min {
        0.0
    } else {
        ((s.value - s.min) / (s.max - s.min)).clamp(0.0, 1.0)
    }
}

/// Does this object react to the pointer by itself (a control), not just catch clicks for its parent?
fn is_control(o: &GameObject) -> bool {
    o.button().is_some()
        || o.slider().is_some()
        || o.toggle().is_some()
        || o.input_field().is_some()
}

/// The topmost element under a point that catches clicks.
pub fn hit(scene: &Scene, placed: &[Placed], at: Vec2) -> Option<Id> {
    let catches = |o: &GameObject| {
        o.image().is_some_and(|i| i.raycast_target)
            || o.text().is_some_and(|t| t.raycast_target)
            || is_control(o)
    };
    placed
        .iter()
        .rev()
        .find(|p| contains(p.rect, at) && scene.get(p.id).is_some_and(catches))
        .map(|p| p.id)
}

/// A function for a script to run because a control was used.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub id: Id,
    pub function: String,
    pub arg: Option<FieldValue>,
}

/// The calls a control's event list asks for, then `own` on the control's own object.
fn calls(list: &[OnClick], arg: Option<FieldValue>, own: &str, id: Id, out: &mut Vec<Call>) {
    for l in list {
        if let Some(t) = l.target.filter(|_| !l.function.is_empty()) {
            out.push(Call {
                id: t,
                function: l.function.clone(),
                arg: arg.clone(),
            })
        }
    }
    out.push(Call {
        id,
        function: own.into(),
        arg,
    });
}

/// What the pointer did this frame, in screen points from the top left.
struct Pointer {
    at: Vec2,
    pressed: bool,
    released: bool,
    down: bool,
    over: Option<Id>,
}

/// Move the pointer over the controls, press them, drag them and type into them. Returns the functions to call.
pub fn interact(scene: &mut Scene, input: &Input) -> Vec<Call> {
    let controls: Vec<Id> = scene
        .objects
        .values()
        .filter(|o| is_control(o))
        .map(|o| o.id)
        .collect();
    if controls.is_empty() {
        return vec![];
    }
    let placed = layout(scene, input.screen);
    let at = vec2(input.mouse_pos.x, input.screen.y - input.mouse_pos.y);
    // A click on a button's label is a click on the button.
    let mut over = hit(scene, &placed, at);
    while let Some(i) = over {
        let o = scene.get(i).unwrap();
        if is_control(o) || o.canvas().is_some() {
            break;
        }
        over = o.parent;
    }
    let (down, was) = (input.mouse[0], input.mouse_prev[0]);
    let ptr = Pointer {
        at,
        pressed: down && !was,
        released: !down && was,
        down,
        over,
    };
    let enter = input.keys.contains("enter") && !input.prev.contains("enter");
    let mut out = vec![];
    for id in controls {
        let Some(rect) = placed.iter().find(|p| p.id == id).map(|p| p.rect) else {
            // Not on screen, so it can't be in use.
            if let Some(o) = scene.get_mut(id) {
                release(o)
            }
            continue;
        };
        let o = scene.get_mut(id).unwrap();
        if let Some(b) = o.button_mut() {
            button(b, id, &ptr, &mut out)
        }
        if let Some(t) = o.toggle_mut() {
            toggle(t, id, &ptr, &mut out)
        }
        if let Some(s) = o.slider_mut() {
            slider(s, id, rect, &ptr, &mut out)
        }
        if let Some(f) = o.input_field_mut() {
            input_field(f, id, &ptr, &input.text, enter, &mut out)
        }
    }
    out
}
fn release(o: &mut GameObject) {
    if let Some(b) = o.button_mut() {
        b.hovered = false;
        b.held = false
    }
    if let Some(t) = o.toggle_mut() {
        t.hovered = false;
        t.held = false
    }
    if let Some(s) = o.slider_mut() {
        s.hovered = false;
        s.held = false
    }
    if let Some(f) = o.input_field_mut() {
        f.focused = false
    }
}
/// Pressed and let go over the same control: a click.
fn clicked(held: &mut bool, hot: bool, p: &Pointer) -> bool {
    if p.pressed {
        *held = hot
    }
    let click = p.released && *held && hot;
    if !p.down {
        *held = false
    }
    click
}
fn button(b: &mut UiButton, id: Id, p: &Pointer, out: &mut Vec<Call>) {
    let hot = b.interactable && p.over == Some(id);
    b.hovered = hot;
    if clicked(&mut b.held, hot, p) {
        calls(&b.on_click, None, "OnClick", id, out)
    }
}
fn toggle(t: &mut UiToggle, id: Id, p: &Pointer, out: &mut Vec<Call>) {
    let hot = t.interactable && p.over == Some(id);
    t.hovered = hot;
    if clicked(&mut t.held, hot, p) {
        t.is_on = !t.is_on;
        calls(
            &t.on_value_changed,
            Some(FieldValue::Bool(t.is_on)),
            "OnValueChanged",
            id,
            out,
        );
    }
}
fn slider(s: &mut UiSlider, id: Id, rect: Vec4, p: &Pointer, out: &mut Vec<Call>) {
    let hot = s.interactable && p.over == Some(id);
    s.hovered = hot;
    if p.pressed {
        s.held = hot
    }
    if !p.down {
        s.held = false
    }
    if !s.held {
        return;
    }
    // The handle's middle follows the pointer, from the left end to the right end.
    let handle_w = rect.w.min(rect.z);
    let t = ((p.at.x - rect.x - handle_w * 0.5) / (rect.z - handle_w).max(1.0)).clamp(0.0, 1.0);
    let mut v = s.min + (s.max - s.min) * t;
    if s.whole_numbers {
        v = v.round()
    }
    if v != s.value {
        s.value = v;
        calls(
            &s.on_value_changed,
            Some(FieldValue::Float(v as f64)),
            "OnValueChanged",
            id,
            out,
        );
    }
}
fn input_field(
    f: &mut UiInput,
    id: Id,
    p: &Pointer,
    typed: &str,
    enter: bool,
    out: &mut Vec<Call>,
) {
    let finish = |f: &mut UiInput, out: &mut Vec<Call>| {
        f.focused = false;
        calls(
            &f.on_end_edit,
            Some(FieldValue::Str(f.text.clone())),
            "OnEndEdit",
            id,
            out,
        );
    };
    // Clicking it starts typing; clicking anywhere else finishes.
    if p.pressed {
        let hot = f.interactable && p.over == Some(id);
        if hot {
            f.focused = true
        } else if f.focused {
            return finish(f, out);
        }
    }
    if !f.focused {
        return;
    }
    let before = f.text.clone();
    let room =
        |f: &UiInput| f.character_limit == 0 || f.text.chars().count() < f.character_limit as usize;
    for ch in typed.chars() {
        if ch == '\u{8}' {
            f.text.pop();
        } else if !ch.is_control() && room(f) {
            f.text.push(ch)
        }
    }
    if f.text != before {
        calls(
            &f.on_value_changed,
            Some(FieldValue::Str(f.text.clone())),
            "OnValueChanged",
            id,
            out,
        )
    }
    if enter {
        finish(f, out)
    }
}

/// The anchor presets of Unity's Rect Transform: name, anchor min, anchor max. The pivot goes with them.
pub const PRESETS: [(&str, [f32; 2], [f32; 2]); 16] = [
    ("Top Left", [0.0, 1.0], [0.0, 1.0]),
    ("Top Center", [0.5, 1.0], [0.5, 1.0]),
    ("Top Right", [1.0, 1.0], [1.0, 1.0]),
    ("Middle Left", [0.0, 0.5], [0.0, 0.5]),
    ("Middle Center", [0.5, 0.5], [0.5, 0.5]),
    ("Middle Right", [1.0, 0.5], [1.0, 0.5]),
    ("Bottom Left", [0.0, 0.0], [0.0, 0.0]),
    ("Bottom Center", [0.5, 0.0], [0.5, 0.0]),
    ("Bottom Right", [1.0, 0.0], [1.0, 0.0]),
    ("Stretch Top", [0.0, 1.0], [1.0, 1.0]),
    ("Stretch Middle", [0.0, 0.5], [1.0, 0.5]),
    ("Stretch Bottom", [0.0, 0.0], [1.0, 0.0]),
    ("Stretch Left", [0.0, 0.0], [0.0, 1.0]),
    ("Stretch Center", [0.5, 0.0], [0.5, 1.0]),
    ("Stretch Right", [1.0, 0.0], [1.0, 1.0]),
    ("Stretch All", [0.0, 0.0], [1.0, 1.0]),
];
/// Pin to a preset without moving or resizing the element on screen. `parent` is the parent's size in UI units.
pub fn set_anchors(r: &mut RectTransform, parent: Vec2, min: Vec2, max: Vec2) {
    let (at, size) = place(Vec2::ZERO, parent, r);
    // The pivot follows the anchors when they meet; when stretched it stays in the middle of that axis.
    let pivot = Vec2::select(min.cmpeq(max), min, Vec2::splat(0.5));
    r.anchor_min = min;
    r.anchor_max = max;
    r.pivot = pivot;
    let (a, b) = (parent * min, parent * max);
    r.size = size - (b - a);
    r.position = at + size * pivot - (a + (b - a) * pivot);
}
/// Drag one edge or corner. `sx`, `sy` are -1 for the left or bottom side, 1 for right or top, 0 to leave that axis.
pub fn resize(r: &mut RectTransform, sx: f32, sy: f32, d: Vec2) {
    for (i, s) in [sx, sy].into_iter().enumerate() {
        if s == 0.0 {
            continue;
        }
        let p = r.pivot[i];
        r.size[i] += s * d[i];
        r.position[i] += d[i] * if s > 0.0 { p } else { 1.0 - p };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rt(
        min: [f32; 2],
        max: [f32; 2],
        pivot: [f32; 2],
        pos: [f32; 2],
        size: [f32; 2],
    ) -> RectTransform {
        RectTransform {
            anchor_min: min.into(),
            anchor_max: max.into(),
            pivot: pivot.into(),
            position: pos.into(),
            size: size.into(),
        }
    }
    #[test]
    fn rects_follow_unitys_rules() {
        let parent = vec2(800.0, 600.0);
        // Centred, 160 by 30.
        assert_eq!(
            place(
                Vec2::ZERO,
                parent,
                &rt([0.5; 2], [0.5; 2], [0.5; 2], [0.0; 2], [160.0, 30.0])
            ),
            (vec2(320.0, 285.0), vec2(160.0, 30.0))
        );
        // Pinned to the top left, 10 in from each side.
        assert_eq!(
            place(
                Vec2::ZERO,
                parent,
                &rt(
                    [0.0, 1.0],
                    [0.0, 1.0],
                    [0.0, 1.0],
                    [10.0, -10.0],
                    [100.0, 20.0]
                )
            ),
            (vec2(10.0, 570.0), vec2(100.0, 20.0))
        );
        // Stretched with a 20 margin all round.
        assert_eq!(
            place(
                Vec2::ZERO,
                parent,
                &rt([0.0; 2], [1.0; 2], [0.5; 2], [0.0; 2], [-40.0, -40.0])
            ),
            (vec2(20.0, 20.0), vec2(760.0, 560.0))
        );
    }
    #[test]
    fn layout_draw_and_click() {
        let mut s = Scene::default();
        let canvas = s.create("Canvas", vec![Kind::canvas()]);
        let b = s.create(
            "Button",
            vec![Kind::rect(100.0, 40.0), Kind::image(), Kind::button()],
        );
        let label = s.create("Text", vec![Kind::rect_stretched(), Kind::text("Go")]);
        let target = s.create("Target", vec![]);
        s.set_parent(b, Some(canvas));
        s.set_parent(label, Some(b));
        s.get_mut(b)
            .unwrap()
            .button_mut()
            .unwrap()
            .on_click
            .push(OnClick {
                target: Some(target),
                function: "Fire".into(),
            });
        let screen = vec2(400.0, 300.0);
        let placed = layout(&s, screen);
        assert_eq!(
            placed.iter().map(|p| p.id).collect::<Vec<_>>(),
            [canvas, b, label]
        );
        assert_eq!(placed[1].rect, vec4(150.0, 130.0, 100.0, 40.0));
        assert_eq!(placed[2].rect, placed[1].rect);
        assert_eq!(draws(&s, &placed).len(), 2);
        // Press on the label, let go on it: one click. Mouse positions count from the bottom.
        let mut input = Input {
            screen,
            mouse_pos: vec2(200.0, 150.0),
            ..Default::default()
        };
        let mut frame = |down: bool| {
            input.mouse_prev = input.mouse;
            input.mouse[0] = down;
            interact(&mut s, &input)
        };
        assert!(frame(false).is_empty());
        assert!(frame(true).is_empty());
        let call = |id, f: &str| Call {
            id,
            function: f.into(),
            arg: None,
        };
        assert_eq!(frame(false), [call(target, "Fire"), call(b, "OnClick")]);
        // A switched-off button does nothing.
        s.get_mut(b).unwrap().button_mut().unwrap().interactable = false;
        input.mouse = [false; 3];
        let mut frame = |down: bool| {
            input.mouse_prev = input.mouse;
            input.mouse[0] = down;
            interact(&mut s, &input)
        };
        frame(true);
        assert!(frame(false).is_empty());
    }
    #[test]
    fn sliders_toggles_and_typing() {
        let mut s = Scene::default();
        let canvas = s.create("Canvas", vec![Kind::canvas()]);
        let sl = s.create("Slider", vec![Kind::rect(220.0, 20.0), Kind::slider()]);
        let tg = s.create("Toggle", vec![Kind::rect(20.0, 20.0), Kind::toggle()]);
        let field = s.create(
            "Field",
            vec![Kind::rect(160.0, 30.0), Kind::image(), Kind::input_field()],
        );
        for (id, y) in [(sl, 100.0), (tg, 0.0), (field, -100.0)] {
            s.set_parent(id, Some(canvas));
            s.get_mut(id).unwrap().rect_mut().unwrap().position.y = y;
        }
        if let Some(x) = s.get_mut(sl).unwrap().slider_mut() {
            x.max = 10.0;
            x.whole_numbers = true;
        }
        let screen = vec2(400.0, 400.0);
        let mut input = Input {
            screen,
            ..Default::default()
        };
        // Mouse positions count from the bottom: y 300 is the slider, 200 the toggle, 100 the field.
        let mut frame = |x: f32, y: f32, down: bool, text: &str, keys: &[&str]| {
            input.mouse_prev = input.mouse;
            input.mouse[0] = down;
            input.mouse_pos = vec2(x, y);
            input.text = text.into();
            input.prev = std::mem::replace(
                &mut input.keys,
                keys.iter().map(|k| k.to_string()).collect(),
            );
            interact(&mut s, &input)
                .into_iter()
                .map(|c| (c.function, c.arg))
                .collect::<Vec<_>>()
        };
        let changed = |v: FieldValue| vec![("OnValueChanged".to_string(), Some(v))];
        // Grab the slider's handle at the left end and drag it past the right end.
        frame(100.0, 300.0, false, "", &[]);
        assert_eq!(frame(100.0, 300.0, true, "", &[]), []);
        assert_eq!(
            frame(400.0, 300.0, true, "", &[]),
            changed(FieldValue::Float(10.0))
        );
        frame(400.0, 300.0, false, "", &[]);
        // Click the toggle: it switches off.
        frame(200.0, 200.0, true, "", &[]);
        assert_eq!(
            frame(200.0, 200.0, false, "", &[]),
            changed(FieldValue::Bool(false))
        );
        // Click into the field, type, rub one letter out, press Enter.
        frame(200.0, 100.0, true, "", &[]);
        frame(200.0, 100.0, false, "", &[]);
        assert_eq!(
            frame(200.0, 100.0, false, "hix\u{8}", &[]),
            changed(FieldValue::Str("hi".into()))
        );
        assert_eq!(
            frame(200.0, 100.0, false, "", &["enter"]),
            [("OnEndEdit".to_string(), Some(FieldValue::Str("hi".into())))]
        );
        let o = |id| s.get(id).unwrap().clone();
        assert_eq!(o(sl).slider().unwrap().value, 10.0);
        assert!(!o(tg).toggle().unwrap().is_on);
        assert!(!o(field).input_field().unwrap().focused);
        // Slider: bar, fill, handle. Toggle: box (now empty). Field: background and its text.
        assert_eq!(draws(&s, &layout(&s, screen)).len(), 3 + 1 + 2);
    }
    #[test]
    fn scaling_and_presets_keep_things_in_place() {
        let c = Canvas {
            scale_mode: ScaleMode::ScaleWithScreenSize,
            scale: 1.0,
            reference: vec2(800.0, 600.0),
            match_height: 0.5,
            sort_order: 0,
        };
        assert!((scale_factor(&c, vec2(1600.0, 1200.0)) - 2.0).abs() < 1e-4);
        assert!((scale_factor(&c, vec2(1600.0, 300.0)) - 1.0).abs() < 1e-4);
        let parent = vec2(800.0, 600.0);
        let mut r = rt([0.5; 2], [0.5; 2], [0.5; 2], [30.0, -20.0], [160.0, 30.0]);
        let before = place(Vec2::ZERO, parent, &r);
        for (_, min, max) in PRESETS {
            set_anchors(&mut r, parent, min.into(), max.into());
            let now = place(Vec2::ZERO, parent, &r);
            assert!(
                (now.0 - before.0).length() < 1e-3 && (now.1 - before.1).length() < 1e-3,
                "{min:?} {max:?}"
            );
        }
        // Dragging the right edge keeps the left edge where it was.
        let mut r = rt([0.5; 2], [0.5; 2], [0.5; 2], [0.0; 2], [100.0, 100.0]);
        resize(&mut r, 1.0, 0.0, vec2(20.0, 0.0));
        assert_eq!(
            place(Vec2::ZERO, parent, &r),
            (vec2(350.0, 250.0), vec2(120.0, 100.0))
        );
        resize(&mut r, -1.0, 1.0, vec2(10.0, 10.0));
        assert_eq!(
            place(Vec2::ZERO, parent, &r),
            (vec2(360.0, 250.0), vec2(110.0, 110.0))
        );
    }
}

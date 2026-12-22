//! The on-screen companion: the Drop beside the pointer and, while a task
//! runs, the label pill (or interactive ConfirmPill) under it, plus optional
//! SpeechBubble beside it, as the macOS overlay draws them (`BuddyViews.swift`).

use super::draw::{Align, Glyph, Hit, Measure, Op, Paint, Rect, Scene};
use super::model::{Bubble, ConfirmPending};
use super::theme::{BuddyState, Font, Palette, Rgba, buddy, radius};

pub const WIDTH: f32 = 560.0;
pub const HEIGHT: f32 = 136.0;
/// Where the Drop's box sits in the window.
pub const DROP_BOX: (f32, f32) = (WIDTH / 2.0 - 16.0, 22.0);
/// The Drop's tip (its hotspot) in window coordinates.
pub const TIP: (f32, f32) = (DROP_BOX.0 + buddy::TIP.0, DROP_BOX.1 + buddy::TIP.1);

/// Where the window goes so the tip rests beside the pointer (both in DIPs).
pub fn origin_for_pointer(px: f32, py: f32) -> (f32, f32) {
    (px + buddy::REST_OFFSET.0 - TIP.0, py + buddy::REST_OFFSET.1 - TIP.1)
}

/// Does the companion follow the pointer in this state? Not while it works
/// or waits, so its pill (Stop / Confirm buttons) can be reached, as on macOS.
pub fn follows(s: BuddyState) -> bool {
    !matches!(s, BuddyState::Working | BuddyState::Waiting)
}

/// Simple layout entry point (kept for unit tests).
pub fn layout(
    state: BuddyState,
    text: &str,
    t: f64,
    clock: f64,
    p: &Palette,
    ms: &dyn Measure,
    hover_stop: bool,
) -> Scene {
    layout_full(
        state,
        text,
        None,
        None,
        0.0,
        t,
        clock,
        p,
        ms,
        hover_stop.then_some(Hit::Stop),
        false,
    )
}

/// Full companion layout with optional `ConfirmPill`, `SpeechBubble`, and live `mic_level`.
#[allow(clippy::too_many_arguments)]
pub fn layout_full(
    state: BuddyState,
    text: &str,
    confirm: Option<&ConfirmPending>,
    bubble: Option<&Bubble>,
    mic_level: f32,
    t: f64,
    clock: f64,
    p: &Palette,
    ms: &dyn Measure,
    hover: Option<Hit>,
    reduced_motion: bool,
) -> Scene {
    let mut s = Scene {
        width: WIDTH,
        height: HEIGHT,
        ..Scene::default()
    };
    let (bx, by) = DROP_BOX;
    let (cx, cy) = (bx + 16.0, by + 16.0);
    // Idle breathing 2 s after the last change.
    let breath = if !reduced_motion && t > 2.0 {
        ((1.0 - (2.0 * std::f64::consts::PI * (t - 2.0) / buddy::BREATH_PERIOD).cos()) / 2.0) as f32
    } else {
        0.0
    };
    // Error: one shake, 6 DIPs, 0.4 s.
    let shake = if !reduced_motion && state == BuddyState::Error && t < 0.4 {
        (6.0 * (t / 0.4 * 3.0 * 2.0 * std::f64::consts::PI).sin() * (1.0 - t / 0.4)) as f32
    } else {
        0.0
    };
    let grow = 1.0 + 0.035 * breath;
    let (gx, gy) = (cx + shake, cy - 1.5 * breath);
    if state == BuddyState::Listening {
        let lv = mic_level.clamp(0.0, 1.0);
        let scale = if reduced_motion { 1.3 } else { 1.0 + lv * 0.9 } * grow;
        let opacity = if reduced_motion { 0.2 + lv * 0.5 } else { 0.55 };
        s.circle(
            gx,
            gy,
            11.0 * scale,
            None,
            Some((p.canopy.opacity(opacity), 1.6 * scale)),
        );
        if !reduced_motion {
            let scale = (1.3 + lv * 1.3) * grow;
            s.circle(gx, gy, 11.0 * scale, None, Some((p.canopy.opacity(0.22), 1.2 * scale)));
        }
    }
    if state == BuddyState::Done && t < 0.6 {
        let b = (t / 0.6) as f32;
        s.circle(
            cx,
            cy,
            11.0 * (0.6 + 1.6 * b),
            None,
            Some((p.landed.opacity(0.5 * (1.0 - b)), 2.0 * (0.6 + 1.6 * b))),
        );
    }
    let (glow, blur) = match state {
        BuddyState::Waiting | BuddyState::Paused => (p.hold.opacity(0.45), 7.0),
        BuddyState::Error => (p.cutaway.opacity(0.4), 6.0),
        BuddyState::Working => (p.canopy.opacity(0.55), 10.0),
        _ => (p.canopy.opacity(0.40), 6.0),
    };
    s.push(Op::Shadow {
        rect: Rect::new(gx - 9.0 * grow, gy - 9.0 * grow, 18.0 * grow, 18.0 * grow),
        radius: 9.0,
        color: glow,
        blur,
        dy: if state == BuddyState::Working { 6.0 } else { 4.0 },
    });
    let size = buddy::SIZE * grow;
    s.push(Op::Drop {
        x: bx + shake - (size - buddy::SIZE) * (16.0 / 28.0),
        y: by - 1.5 * breath - (size - buddy::SIZE) * (16.0 / 28.0),
        size,
        state,
        shimmer: (state == BuddyState::Thinking).then(|| ((clock % 1.1) / 1.1) as f32),
    });

    if confirm.is_none()
        && let Some(b) = bubble
        && b.opacity(clock) > 0.02
    {
        speech_bubble(&mut s, b, clock, p, ms, cx + 24.0, cy);
    }

    if let Some(c) = confirm {
        confirm_pill(&mut s, c, p, ms, cx, cy + buddy::PILL_GAP + 18.0, hover);
    } else if state != BuddyState::Idle && !text.is_empty() {
        pill(
            &mut s,
            state,
            text,
            clock,
            p,
            ms,
            cx,
            cy + buddy::PILL_GAP + 15.0,
            hover == Some(Hit::Stop),
        );
    }
    s
}

/// Countdown ring + summary + "in N s" + Cancel / Do it now (1:1 `ConfirmPill`).
#[allow(clippy::too_many_arguments)]
fn confirm_pill(
    s: &mut Scene,
    c: &ConfirmPending,
    p: &Palette,
    ms: &dyn Measure,
    cx: f32,
    cy: f32,
    hover: Option<Hit>,
) {
    let secs = c.remaining.ceil().max(0.0) as u32;
    let in_s = format!("in {secs} s");
    let cancel_w = ms.width("Cancel", Font::LABEL).ceil() + 18.0;
    let now_w = ms.width("Now", Font::LABEL).ceil() + 18.0;
    let in_w = ms.width(&in_s, Font::CALLOUT).ceil() + 2.0;
    let fixed = 6.0 + 22.0 + 8.0 + 8.0 + in_w + 8.0 + 0.5 + 8.0 + cancel_w + 8.0 + now_w + 6.0;
    let max_sum = (WIDTH - 16.0 - fixed).max(60.0);
    let sum_w = ms.width(&c.summary, Font::LABEL).ceil().min(max_sum);
    let w = (fixed + sum_w).min(WIDTH - 8.0);
    let r = Rect::new((cx - w / 2.0).clamp(4.0, WIDTH - w - 4.0), cy - 17.0, w, 34.0);

    s.push(Op::Shadow {
        rect: r,
        radius: 17.0,
        color: Rgba::BLACK.opacity(0.18),
        blur: 10.0,
        dy: 6.0,
    });
    s.fill(r, 17.0, p.surface.opacity(0.97));
    s.stroke(r.inset(0.25, 0.25), 17.0, p.hairline_strong, 0.75);
    // Body hit area first so buttons win on hit-testing while hovering anywhere pauses countdown.
    s.hit_area(r, Hit::ConfirmBody);

    // Countdown ring (22x22)
    let rx = r.x + 6.0 + 11.0;
    let ry = r.mid_y();
    let track = if c.hovering {
        p.hold.opacity(0.20)
    } else {
        p.ink.opacity(0.12)
    };
    s.circle(rx, ry, 11.0, None, Some((track, 2.2)));
    let frac = if c.total > 0.0 {
        (c.remaining / c.total).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    s.arc(
        rx,
        ry,
        11.0,
        -std::f32::consts::FRAC_PI_2,
        std::f32::consts::TAU * frac,
        p.hold,
        2.2,
    );
    s.text(
        Rect::new(rx - 10.0, ry - 9.0, 20.0, 18.0),
        secs.to_string(),
        Font::MONO_STRONG,
        p.ink,
        Align::Center,
    );

    let mut x = r.x + 6.0 + 22.0 + 8.0;
    s.text(
        Rect::new(x, r.y, sum_w + 2.0, r.h),
        c.summary.clone(),
        Font::LABEL,
        p.ink,
        Align::Leading,
    );
    x += sum_w + 8.0;
    s.text(
        Rect::new(x, r.y, in_w, r.h),
        in_s,
        Font::CALLOUT,
        p.ink2,
        Align::Leading,
    );
    x += in_w + 8.0;
    s.push(Op::Line {
        from: (x, r.mid_y() - 9.0),
        to: (x, r.mid_y() + 9.0),
        color: p.hairline_strong,
        width: 0.5,
    });
    x += 8.5;

    let cancel_r = Rect::new(x, r.mid_y() - 11.0, cancel_w, 22.0);
    s.fill(
        cancel_r,
        11.0,
        p.ink
            .opacity(if hover == Some(Hit::ConfirmCancel) { 0.14 } else { 0.07 }),
    );
    s.text(cancel_r, "Cancel", Font::LABEL, p.ink, Align::Center);
    s.hit_area(cancel_r, Hit::ConfirmCancel);

    x = cancel_r.right() + 8.0;
    let now_r = Rect::new(x, r.mid_y() - 11.0, now_w, 22.0);
    if hover == Some(Hit::ConfirmApprove) {
        s.fill(now_r, 11.0, p.canopy_soft);
    }
    s.text(now_r, "Now", Font::LABEL, p.canopy, Align::Center);
    s.hit_area(now_r, Hit::ConfirmApprove);
}

#[allow(clippy::too_many_arguments)]
fn speech_bubble(s: &mut Scene, b: &Bubble, clock: f64, p: &Palette, ms: &dyn Measure, left: f32, cy: f32) {
    let alpha = b.opacity(clock);
    let visible = b.visible_chars(clock);
    let shown: String = b.text.chars().take(visible).collect();
    if shown.is_empty() && !b.transcript {
        return;
    }
    let max_w = (WIDTH - left - 12.0).min(240.0);
    let tw = (max_w - 24.0).max(40.0);
    let line_w = ms.width(&shown, Font::BUBBLE).ceil().min(tw) + 4.0;
    let th = ms
        .height(&shown, Font::BUBBLE, line_w.max(60.0))
        .ceil()
        .clamp(16.0, 62.0);
    let bw = (line_w + 24.0).min(max_w);
    let bh = th + 18.0;
    let dy = -4.0 * (1.0 - alpha);
    let r = Rect::new(left, (cy - bh / 2.0 + dy).max(4.0), bw, bh);

    s.push(Op::Shadow {
        rect: r,
        radius: radius::BUBBLE,
        color: Rgba::BLACK.opacity(0.14 * alpha),
        blur: 8.0,
        dy: 4.0,
    });
    s.fill(r, radius::BUBBLE, p.surface.opacity(0.95 * alpha));
    s.stroke(r.inset(0.25, 0.25), radius::BUBBLE, p.hairline.opacity(alpha), 0.75);
    s.push(Op::BubbleTail {
        edge: r.x,
        cy: r.mid_y(),
        fill: p.surface.opacity(0.95 * alpha),
        stroke: p.hairline.opacity(alpha),
    });
    let fg = if b.transcript {
        p.ink2.opacity(alpha)
    } else {
        p.ink.opacity(alpha)
    };
    s.wrapped(Rect::new(r.x + 12.0, r.y + 9.0, bw - 24.0, th), shown, Font::BUBBLE, fg);
    if b.transcript && (clock % 1.0) < 0.5 {
        let cx_cur = (r.x + 12.0 + line_w).min(r.right() - 8.0);
        let cy_cur = if th > 22.0 { r.bottom() - 9.0 - 15.0 } else { r.y + 9.0 };
        s.push(Op::RoundRect {
            rect: Rect::new(cx_cur, cy_cur, 1.5, 15.0),
            radius: 0.5,
            fill: Some(Paint::Solid(p.canopy.opacity(alpha))),
            stroke: None,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn pill(
    s: &mut Scene,
    state: BuddyState,
    text: &str,
    clock: f64,
    p: &Palette,
    ms: &dyn Measure,
    cx: f32,
    cy: f32,
    hover: bool,
) {
    let tw = ms.width(text, Font::LABEL).ceil().min(WIDTH - 60.0);
    let w = 10.0 + 6.0 + 7.0 + tw + 7.0 + 18.0 + 4.0;
    let r = Rect::new((cx - w / 2.0).max(1.0), cy - 13.0, w, 26.0);
    s.push(Op::Shadow {
        rect: r,
        radius: 13.0,
        color: Rgba::BLACK.opacity(0.16),
        blur: 9.0,
        dy: 6.0,
    });
    s.fill(r, 13.0, p.surface.opacity(0.96));
    s.stroke(r.inset(0.25, 0.25), 13.0, p.hairline, 0.5);
    let dot_a = if state == BuddyState::Listening {
        0.55 + 0.45 * (2.0 * std::f64::consts::PI * clock / 1.2).cos() as f32
    } else {
        1.0
    };
    s.circle(r.x + 13.0, r.mid_y(), 3.0, Some(p.dot(state).opacity(dot_a)), None);
    let label = Rect::new(r.x + 23.0, r.y, tw + 2.0, 26.0);
    s.text(label, text, Font::LABEL, p.ink, Align::Leading);
    let (sx, sy) = (r.right() - 4.0 - 9.0, r.mid_y());
    s.circle(sx, sy, 9.0, Some(p.ink.opacity(if hover { 0.18 } else { 0.10 })), None);
    s.glyph(Glyph::Square, sx, sy, 7.0, p.ink);
    s.hit_area(Rect::new(sx - 11.0, sy - 11.0, 22.0, 22.0), Hit::Stop);
}

#[cfg(test)]
mod tests {
    use super::super::draw::Estimate;
    use super::*;

    #[test]
    fn listening_rings_follow_input_even_at_silence() {
        for (level, clock) in [(0.0, 0.0), (0.0, 1.3), (0.005, 0.8), (1.0, 0.9)] {
            let s = layout_full(
                BuddyState::Listening,
                "",
                None,
                None,
                level,
                0.0,
                clock,
                &Palette::light(),
                &Estimate,
                None,
                false,
            );
            let Op::Ellipse { rx, .. } = s.ops[0] else {
                panic!("missing listening ring")
            };
            assert_eq!(rx, 11.0 * (1.0 + level * 0.9));
        }
    }

    #[test]
    fn reduced_motion_uses_one_fixed_ring_with_level_dependent_opacity() {
        let p = Palette::light();
        for level in [0.0, 0.5, 1.0] {
            let scene = layout_full(
                BuddyState::Listening,
                "",
                None,
                None,
                level,
                3.8,
                0.0,
                &p,
                &Estimate,
                None,
                true,
            );
            let rings: Vec<_> = scene
                .ops
                .iter()
                .filter_map(|op| match op {
                    Op::Ellipse {
                        rx,
                        stroke: Some((color, _)),
                        ..
                    } => Some((*rx, *color)),
                    _ => None,
                })
                .collect();
            assert_eq!(rings, vec![(11.0 * 1.3, p.canopy.opacity(0.2 + level * 0.5))]);
        }
    }

    #[test]
    fn idle_shows_only_the_drop() {
        let s = layout(BuddyState::Idle, "", 0.0, 0.0, &Palette::light(), &Estimate, false);
        assert!(s.ops.iter().any(|o| matches!(o, Op::Drop { .. })));
        assert!(s.hits.is_empty());
        assert!(s.texts().is_empty());
    }

    #[test]
    fn a_working_drop_has_a_pill_with_stop() {
        let s = layout(
            BuddyState::Working,
            "Working",
            0.5,
            0.5,
            &Palette::dark(),
            &Estimate,
            false,
        );
        assert_eq!(s.texts(), vec!["Working"]);
        let stop = s.hits[0].0;
        assert!(stop.right() <= WIDTH && stop.bottom() <= HEIGHT);
        assert!(!follows(BuddyState::Working));
        assert!(follows(BuddyState::Thinking));
    }

    #[test]
    fn confirm_pill_replaces_label_pill_with_cancel_and_approve() {
        let c = ConfirmPending {
            id: "k1".into(),
            summary: "Press Return (send)".into(),
            total: 10.0,
            remaining: 7.4,
            hovering: false,
            shown_at: 0.0,
        };
        let s = layout_full(
            BuddyState::Waiting,
            "Waiting",
            Some(&c),
            None,
            0.0,
            0.5,
            0.5,
            &Palette::light(),
            &Estimate,
            None,
            false,
        );
        assert!(s.texts().contains(&"Cancel"));
        assert!(s.texts().contains(&"Now"));
        assert!(s.texts().contains(&"in 8 s"));
        assert!(s.hits.iter().any(|(_, h)| *h == Hit::ConfirmCancel));
        assert!(s.hits.iter().any(|(_, h)| *h == Hit::ConfirmApprove));
    }

    #[test]
    fn the_tip_rests_beside_the_pointer() {
        let (x, y) = origin_for_pointer(500.0, 300.0);
        assert_eq!((x + TIP.0, y + TIP.1), (524.0, 320.0));
    }

    #[test]
    fn confirm_pill_suppresses_overlapping_speech_bubble() {
        let c = ConfirmPending {
            id: "k2".into(),
            summary: "Delete file".into(),
            total: 5.0,
            remaining: 4.0,
            hovering: false,
            shown_at: 0.0,
        };
        let b = Bubble::say("Should stay hidden behind confirm".into(), 0.0);
        let s = layout_full(
            BuddyState::Waiting,
            "Waiting",
            Some(&c),
            Some(&b),
            0.0,
            0.5,
            1.0,
            &Palette::light(),
            &Estimate,
            None,
            false,
        );
        assert!(s.texts().contains(&"Delete file"));
        assert!(!s.texts().iter().any(|t| t.contains("Should stay hidden")));
    }
}

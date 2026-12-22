//! The History window, as the macOS app's (`HistoryView.swift`): searchable
//! task list grouped Today / Yesterday / Earlier on the left; chosen task's
//! steps + 6-clock timing bars on the right, with full-prompt Replay in
//! Dry-run and Copy log. 780 x 520.

use super::draw::{Align, FieldId, Glyph, Hit, Input, Measure, Op, Rect, Scene};
use super::model::{self, Record, StepClocks, StepStatus};
use super::theme::{Font, Palette, Rgba, radius};

pub const WIDTH: f32 = 780.0;
pub const HEIGHT: f32 = 520.0;
const SIDEBAR: f32 = 230.0;
const ROW: f32 = 34.0;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct View {
    pub selected: usize,
    /// Search filter query (`FieldId::HistorySearch`).
    pub query: String,
    /// How far the list is scrolled, in DIPs.
    pub list_scroll: f32,
    pub detail_scroll: f32,
    pub hover: Option<Hit>,
    pub copied: bool,
}

/// Indices into `records` matching `query` (case-insensitive substring over title, prompt, or steps).
pub fn filtered_indices(records: &[Record], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return (0..records.len()).collect();
    }
    records
        .iter()
        .enumerate()
        .filter(|(_, r)| {
            r.title.to_lowercase().contains(&q)
                || r.prompt().to_lowercase().contains(&q)
                || r.steps.iter().any(|s| s.to_lowercase().contains(&q))
        })
        .map(|(i, _)| i)
        .collect()
}

/// Day buckets by local midnight: `offset` is the local time zone's offset
/// from UTC in seconds.
pub fn group(started: i64, unix_now: i64, offset: i64) -> &'static str {
    let day = |t: i64| (t + offset).div_euclid(86_400);
    match day(unix_now) - day(started) {
        0 => "Today",
        1 => "Yesterday",
        _ => "Earlier",
    }
}

/// "14:05" in local time.
pub fn clock(t: i64, offset: i64) -> String {
    let s = (t + offset).rem_euclid(86_400);
    format!("{:02}:{:02}", s / 3600, (s % 3600) / 60)
}

pub fn layout(records: &[Record], v: &View, p: &Palette, ms: &dyn Measure, unix: i64, offset: i64) -> Scene {
    let mut s = Scene {
        width: WIDTH,
        height: HEIGHT,
        ..Scene::default()
    };
    s.fill(Rect::new(0.0, 0.0, WIDTH, HEIGHT), 0.0, p.surface);
    s.fill(Rect::new(0.0, 0.0, SIDEBAR, HEIGHT), 0.0, p.surface_sunken);
    s.push(Op::Line {
        from: (SIDEBAR, 0.0),
        to: (SIDEBAR, HEIGHT),
        color: p.hairline,
        width: 1.0,
    });

    // Search field at top of sidebar
    let search_r = Rect::new(10.0, 10.0, SIDEBAR - 20.0, 26.0);
    s.fill(search_r, 6.0, p.surface);
    s.stroke(search_r.inset(0.25, 0.25), 6.0, p.hairline_strong, 0.5);
    s.hit_area(search_r, Hit::Input(FieldId::HistorySearch));
    s.inputs.push(Input {
        id: FieldId::HistorySearch,
        rect: search_r,
        secret: false,
        mono: false,
        placeholder: "Search tasks".into(),
        value: v.query.clone(),
    });

    let visible = filtered_indices(records, &v.query);
    if visible.is_empty() {
        let msg = if records.is_empty() {
            "No tasks yet"
        } else {
            "No tasks match your search"
        };
        s.text(
            Rect::new(SIDEBAR, 0.0, WIDTH - SIDEBAR, HEIGHT),
            msg,
            Font::BODY,
            p.ink2,
            Align::Center,
        );
        return s;
    }

    let active_idx = if visible.contains(&v.selected) {
        v.selected
    } else {
        visible[0]
    };

    // The list (clipped below the search bar).
    let list_clip = Rect::new(0.0, 44.0, SIDEBAR, HEIGHT - 44.0);
    s.push(Op::Clip(Some(list_clip)));
    let mut y = 48.0 - v.list_scroll;
    let mut last = "";
    for &i in &visible {
        let r = &records[i];
        let g = group(r.started, unix, offset);
        if g != last {
            if y > 24.0 && y < HEIGHT {
                s.text(
                    Rect::new(16.0, y, SIDEBAR - 32.0, 22.0),
                    g,
                    Font::CAPTION,
                    p.ink3,
                    Align::Leading,
                );
            }
            y += 24.0;
            last = g;
        }
        if y + ROW > 44.0 && y < HEIGHT {
            let row = Rect::new(8.0, y, SIDEBAR - 16.0, ROW);
            if i == active_idx {
                s.fill(row, 6.0, p.canopy.opacity(0.14));
            } else if v.hover == Some(Hit::Select(i)) {
                s.fill(row, 6.0, p.ink.opacity(0.05));
            }
            let cy = row.mid_y();
            if r.landed {
                s.circle(row.x + 16.0, cy, 8.0, Some(p.canopy_soft), None);
                s.glyph(super::draw::Glyph::Check, row.x + 16.0, cy, 7.5, p.canopy);
            } else {
                s.circle(row.x + 16.0, cy, 8.0, Some(p.cutaway.opacity(0.14)), None);
                s.glyph(super::draw::Glyph::Cross, row.x + 16.0, cy, 7.0, p.cutaway);
            }
            let d = model::format_duration(r.duration);
            let dw = ms.width(&d, Font::MONO).ceil() + 2.0;
            s.text(
                Rect::new(row.right() - 8.0 - dw, row.y, dw, ROW),
                d,
                Font::MONO,
                p.ink3,
                Align::Trailing,
            );
            let tw = row.w - 32.0 - 16.0 - dw;
            s.text(
                Rect::new(row.x + 32.0, row.y + 2.0, tw, 17.0),
                r.title.clone(),
                Font::BODY,
                p.ink,
                Align::Leading,
            );
            s.text(
                Rect::new(row.x + 32.0, row.y + 18.0, tw, 14.0),
                clock(r.started, offset),
                Font::CAPTION,
                p.ink3,
                Align::Leading,
            );
            let hit_top = row.y.max(list_clip.y);
            let hit_bot = row.bottom().min(list_clip.bottom());
            if hit_bot > hit_top {
                s.hit_area(Rect::new(row.x, hit_top, row.w, hit_bot - hit_top), Hit::Select(i));
            }
        }
        y += ROW;
    }
    s.push(Op::Clip(None));

    // The detail.
    let r = &records[active_idx];
    let x = SIDEBAR + 20.0;
    let w = WIDTH - x - 20.0;
    let mut y = 20.0 - v.detail_scroll;
    let prompt_text = &r.title;
    let th = ms.height(prompt_text, Font::TITLE, w).ceil();
    s.wrapped(Rect::new(x, y, w, th), prompt_text, Font::TITLE, p.ink);
    y += th + 4.0;
    let mode = if r.mode.is_empty() {
        String::new()
    } else {
        format!(" \u{b7} {}", r.mode)
    };
    let mut meta = format!(
        "{} {}{} \u{b7} {} actions \u{b7} {:.1} s{}",
        group(r.started, unix, offset),
        clock(r.started, offset),
        mode,
        r.steps.len(),
        r.duration,
        if r.landed { "" } else { " \u{b7} did not finish" }
    );
    let waited: f64 = r.step_waited.iter().sum();
    if waited > 0.0 {
        meta.push_str(&format!(", {waited:.1} s of it waiting for you"));
    }
    let h = ms.height(&meta, Font::CAPTION, w).ceil().max(16.0);
    s.wrapped(Rect::new(x, y, w, h), meta, Font::CAPTION, p.ink2);
    y += h + 14.0;

    let mut lx = x;
    for (lbl, col) in clock_palette(p) {
        s.fill(Rect::new(lx, y + 2.5, 8.0, 8.0), 2.0, col);
        let lw = ms.width(lbl, Font::CAPTION).ceil() + 2.0;
        s.text(
            Rect::new(lx + 12.0, y, lw, 13.0),
            lbl,
            Font::CAPTION,
            p.ink2,
            Align::Leading,
        );
        lx += 12.0 + lw + 12.0;
    }
    hatch(&mut s, Rect::new(lx, y + 2.5, 8.0, 8.0), p);
    s.text(
        Rect::new(lx + 12.0, y, x + w - lx - 12.0, 13.0),
        "Waited for you",
        Font::CAPTION,
        p.ink2,
        Align::Leading,
    );
    y += 27.0;
    let scale = r.step_clocks.iter().map(StepClocks::total_ms).fold(1.0_f64, f64::max);

    if r.steps.is_empty() {
        s.text(
            Rect::new(x, y, w, 20.0),
            "No actions: the brain answered without acting.",
            Font::CALLOUT,
            p.ink2,
            Align::Leading,
        );
        y += 30.0;
    }
    for (n, step) in r.steps.iter().enumerate() {
        let line = r.lines.get(n).cloned().unwrap_or_default();
        let secs = r.step_seconds.get(n).copied().unwrap_or(0.0);
        let waited = r.step_waited.get(n).copied().unwrap_or_default();
        let cy = y + 25.0;
        s.text(
            Rect::new(x, y, 16.0, 50.0),
            (n + 1).to_string(),
            Font::MONO,
            p.ink3,
            Align::Leading,
        );
        s.text(
            Rect::new(x + 26.0, y + 9.0, 170.0, 16.0),
            line,
            Font::MONO,
            p.ink,
            Align::Leading,
        );
        s.text(
            Rect::new(x + 26.0, y + 27.0, 170.0, 14.0),
            step.clone(),
            Font::CAPTION,
            p.ink3,
            Align::Leading,
        );
        match r.step_status.get(n) {
            Some(StepStatus::Done) => s.glyph(Glyph::Check, x + 206.0, cy, 9.0, p.canopy),
            Some(StepStatus::Failed) => s.glyph(Glyph::Cross, x + 206.0, cy, 9.0, p.cutaway),
            _ => {}
        }
        let bar = Rect::new(x + 220.0, if waited > 0.0 { cy - 12.0 } else { cy - 5.0 }, 230.0, 10.0);
        if let Some(cl) = r.step_clocks.get(n) {
            draw_clock_bar(&mut s, cl, bar, p, scale, waited);
        }
        if waited > 0.0 {
            s.text(
                Rect::new(bar.x, bar.bottom() + 2.0, bar.w, 12.0),
                format!("waited {waited:.1} s for you"),
                Font::ui(9.5, 400),
                p.hold,
                Align::Leading,
            );
        }
        s.text(
            Rect::new(x + w - 58.0, y, 58.0, 50.0),
            format!("{secs:.2} s"),
            Font::MONO_STRONG,
            p.ink,
            Align::Trailing,
        );
        y += 50.0;
        if n + 1 < r.steps.len() {
            s.hline(y, x, x + w, p.hairline);
        }
    }
    y += 14.0;
    let mut bx = x;
    for (text, h) in [("Replay in Dry-run", Hit::Replay), ("Copy log", Hit::CopyLog)] {
        let bw = ms.width(text, Font::ui(12.5, 500)).ceil() + 24.0;
        let b = Rect::new(bx, y, bw, 28.0);
        s.fill(
            b,
            radius::BUTTON,
            if v.hover == Some(h) {
                p.surface_sunken
            } else {
                p.surface
            },
        );
        s.stroke(b.inset(0.25, 0.25), radius::BUTTON, p.hairline_strong, 0.5);
        s.text(b, text, Font::ui(12.5, 500), p.ink, Align::Center);
        s.hit_area(b, h);
        bx += bw + 8.0;
    }
    if v.copied {
        s.text(
            Rect::new(bx + 4.0, y, 80.0, 28.0),
            "Copied",
            Font::CAPTION,
            p.ink2,
            Align::Leading,
        );
    }
    s.content_height = (y + v.detail_scroll + 48.0).max(HEIGHT);
    s
}

fn clock_palette(p: &Palette) -> [(&'static str, Rgba); 6] {
    [
        ("See", p.ink3),
        ("Send", p.ink3.opacity(0.5)),
        ("Think", p.canopy),
        ("Act", p.canopy_hi.opacity(0.6)),
        ("App", p.sky),
        ("Check", p.sky.opacity(0.45)),
    ]
}

/// SwiftUI Hatch, clipped to its own bounds on the CPU to preserve the window clip.
fn hatch(s: &mut Scene, r: Rect, p: &Palette) {
    s.fill(r, 2.0, p.hold.opacity(0.25));
    let mut dx = -r.h;
    while dx < r.w {
        let left = dx.max(0.0);
        let right = (dx + r.h).min(r.w);
        if right > left {
            s.push(Op::Line {
                from: (r.x + left, r.bottom() - (left - dx)),
                to: (r.x + right, r.bottom() - (right - dx)),
                color: p.hold,
                width: 1.6,
            });
        }
        dx += 4.0;
    }
}

fn draw_clock_bar(s: &mut Scene, cl: &StepClocks, r: Rect, p: &Palette, scale: f64, waited: f64) {
    let vals = [
        cl.obs.unwrap_or(0.0),
        cl.net.unwrap_or(0.0),
        cl.inf.unwrap_or(0.0) + cl.line.unwrap_or(0.0),
        cl.disp.unwrap_or(0.0),
        cl.app.unwrap_or(0.0),
        cl.fb.unwrap_or(0.0),
    ];
    let mut x = r.x;
    for (i, (value, (_, color))) in vals.into_iter().zip(clock_palette(p)).enumerate() {
        if value <= 0.0 || x >= r.right() {
            continue;
        }
        let width = ((value / scale) as f32 * r.w).max(1.5).min(r.right() - x);
        let hatch_width = if i == 3 {
            ((waited * 1000.0 / scale) as f32 * r.w).clamp(0.0, width)
        } else {
            0.0
        };
        if width > hatch_width {
            s.fill(Rect::new(x, r.y, width - hatch_width, r.h), 2.0, color);
        }
        if hatch_width > 0.0 {
            hatch(s, Rect::new(x + width - hatch_width, r.y, hatch_width, r.h), p);
        }
        x += width + 1.0;
    }
}

/// The chosen task's log, one command per line with its time.
pub fn log(r: &Record) -> String {
    r.lines
        .iter()
        .zip(r.step_seconds.iter().chain(std::iter::repeat(&0.0)))
        .map(|(l, s)| format!("{l}\t{s:.2} s"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::super::draw::Estimate;
    use super::*;

    fn rec(title: &str, started: i64, landed: bool) -> Record {
        Record {
            title: title.into(),
            full_prompt: Some(format!("{title} with full prompt details")),
            started,
            duration: 3.0,
            landed,
            steps: vec!["Clicked".into()],
            step_seconds: vec![1.25],
            step_status: vec![],
            step_waited: vec![],
            step_clocks: vec![StepClocks {
                obs: Some(20.0),
                inf: Some(400.0),
                disp: Some(15.0),
                ..StepClocks::default()
            }],
            lines: vec!["click 1 2".into()],
            mode: "Dry-run".into(),
        }
    }

    #[test]
    fn tasks_are_grouped_by_local_day() {
        let now = 10 * 86_400 + 3600; // 01:00 UTC
        assert_eq!(group(now - 60, now, 0), "Today");
        assert_eq!(group(now - 7200, now, 0), "Yesterday");
        assert_eq!(group(now - 7200, now, 7200), "Today", "UTC+2: still the same local day");
        assert_eq!(group(now - 5 * 86_400, now, 0), "Earlier");
        assert_eq!(clock(now, 8 * 3600), "09:00");
    }

    #[test]
    fn the_list_and_the_detail_show_the_task_and_filter() {
        let now = 10 * 86_400 + 43_200;
        let records = vec![
            rec("Rename files", now - 60, true),
            rec("Old one", now - 3 * 86_400, false),
        ];
        let s = layout(&records, &View::default(), &Palette::light(), &Estimate, now, 0);
        let t = s.texts();
        for want in [
            "Today",
            "Earlier",
            "Rename files",
            "Old one",
            "click 1 2",
            "See",
            "Think",
            "Replay in Dry-run",
            "Copy log",
        ] {
            assert!(t.contains(&want), "{want} missing from {t:?}");
        }
        assert!(s.hits.iter().any(|(_, h)| *h == Hit::Select(1)));
        assert_eq!(filtered_indices(&records, "old"), vec![1]);
        assert_eq!(log(&records[0]), "click 1 2\t1.25 s");
    }

    #[test]
    fn waiting_is_measured_in_seconds_and_hatched_only_inside_act() {
        let mut record = rec("Save", 10, true);
        record.step_status = vec![StepStatus::Done];
        record.step_waited = vec![0.75];
        record.step_clocks[0].disp = Some(1000.0);
        let s = layout(&[record], &View::default(), &Palette::light(), &Estimate, 10, 0);
        assert!(s.texts().contains(&"waited 0.8 s for you"));
        assert!(s.ops.iter().any(|op| matches!(
            op,
            Op::Glyph {
                glyph: Glyph::Check,
                ..
            }
        )));
        assert!(
            s.ops
                .iter()
                .filter(|op| matches!(op, Op::Line { width: 1.6, .. }))
                .count()
                > 4
        );
    }

    #[test]
    fn empty_history_says_so() {
        let s = layout(&[], &View::default(), &Palette::dark(), &Estimate, 0, 0);
        assert!(s.texts().contains(&"No tasks yet"));
    }
}

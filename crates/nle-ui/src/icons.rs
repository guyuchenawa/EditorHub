//! Minimalist 1.5px-stroke vector wireframe icon library drawn via `egui::Painter`.
//!
//! All icons use a normalized 16×16 optical coordinate box mapped onto the target `Rect`
//! with consistent 1.5px stroke weight and clean geometric silhouettes. Zero emojis.

use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    // Navigation & Workspace Modes
    Home,
    Video,
    Audio,
    Picture,
    Encoder,

    // Transport
    Play,
    Pause,
    StepBack,
    StepForward,
    JumpStart,
    JumpEnd,

    // Timeline Tools
    Select,
    Razor,
    Ripple,
    Roll,
    Slip,
    Slide,
    Snap,

    // Track & Layer Controls
    Mute,
    Volume,
    Solo,
    Lock,
    Unlock,
    Eye,
    EyeOff,

    // Studio Actions
    Import,
    Export,
    Folder,
    Key,
    Undo,
    Redo,
    Plus,
    Trash,
    Metronome,
    PianoRoll,
    Sliders,
    Proxy,
    // Picture Workspace Tools
    Move,
    Marquee,
    Lasso,
    MagicWand,
    Crop,
    Eyedropper,
    Healing,
    CloneStamp,
    FillBucket,
    Gradient,
    TextTool,
    Hand,
    Zoom,
    LayerGroup,
    AdjustLayer,
    LayerMask,
    Duplicate,
    WandCutout,
    Sparkles,
    Brush,
    Eraser,
    Close,
    PanelLeft,
    PanelRight,
    Settings,
}

/// Draws a crisp minimalist vector icon centered inside `rect` using a uniform 1.5px stroke.
pub fn draw_icon(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let side = rect.width().min(rect.height()).max(8.0);
    let box_rect = Rect::from_center_size(rect.center(), Vec2::splat(side));
    let s = side / 16.0;
    let p = |x: f32, y: f32| Pos2::new(box_rect.left() + x * s, box_rect.top() + y * s);
    let stroke = Stroke::new(1.5_f32, color);
    let thin = Stroke::new(1.25_f32, color);

    let poly = |pts: &[Pos2], closed: bool| {
        if closed {
            painter.add(Shape::closed_line(pts.to_vec(), stroke));
        } else {
            painter.add(Shape::line(pts.to_vec(), stroke));
        }
    };

    match icon {
        Icon::Home => {
            // Clean architectural house silhouette
            poly(&[p(2.2, 7.6), p(8.0, 2.5), p(13.8, 7.6)], false);
            poly(
                &[p(4.0, 6.8), p(4.0, 13.5), p(12.0, 13.5), p(12.0, 6.8)],
                false,
            );
            painter.line_segment([p(6.8, 13.5), p(6.8, 9.8)], thin);
            painter.line_segment([p(6.8, 9.8), p(9.2, 9.8)], thin);
            painter.line_segment([p(9.2, 9.8), p(9.2, 13.5)], thin);
        }
        Icon::Video => {
            // Film frame with centered play glyph
            let frame = Rect::from_min_max(p(2.0, 3.2), p(14.0, 12.8));
            painter.rect_stroke(frame, CornerRadius::same(2), stroke, StrokeKind::Middle);
            poly(&[p(6.8, 5.8), p(10.8, 8.0), p(6.8, 10.2)], true);
        }
        Icon::Audio => {
            // 5 balanced vertical waveform bars
            for (x, top, bot) in [
                (2.8, 6.5, 9.5),
                (5.4, 4.2, 11.8),
                (8.0, 2.5, 13.5),
                (10.6, 4.8, 11.2),
                (13.2, 6.8, 9.2),
            ] {
                painter.line_segment([p(x, top), p(x, bot)], stroke);
            }
        }
        Icon::Picture => {
            // Layered canvas frame + horizon mountain stroke
            let frame = Rect::from_min_max(p(2.2, 2.8), p(13.8, 13.2));
            painter.rect_stroke(frame, CornerRadius::same(2), stroke, StrokeKind::Middle);
            painter.circle_filled(p(5.6, 6.0), 1.1 * s, color);
            poly(&[p(3.2, 11.8), p(6.6, 8.2), p(9.2, 10.6), p(11.4, 7.6), p(13.0, 11.8)], false);
        }
        Icon::Play => {
            let pts = vec![p(4.4, 3.0), p(13.0, 8.0), p(4.4, 13.0)];
            painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::Pause => {
            let l = Rect::from_min_max(p(4.0, 3.0), p(6.6, 13.0));
            let r = Rect::from_min_max(p(9.4, 3.0), p(12.0, 13.0));
            painter.rect_filled(l, CornerRadius::same(1), color);
            painter.rect_filled(r, CornerRadius::same(1), color);
        }
        Icon::StepBack => {
            painter.line_segment([p(4.2, 3.5), p(4.2, 12.5)], stroke);
            poly(&[p(11.8, 3.8), p(6.6, 8.0), p(11.8, 12.2)], true);
        }
        Icon::StepForward => {
            poly(&[p(4.2, 3.8), p(9.4, 8.0), p(4.2, 12.2)], true);
            painter.line_segment([p(11.8, 3.5), p(11.8, 12.5)], stroke);
        }
        Icon::JumpStart => {
            painter.line_segment([p(3.2, 3.5), p(3.2, 12.5)], stroke);
            poly(&[p(8.8, 4.0), p(5.0, 8.0), p(8.8, 12.0)], false);
            poly(&[p(13.0, 4.0), p(9.2, 8.0), p(13.0, 12.0)], false);
        }
        Icon::JumpEnd => {
            poly(&[p(3.0, 4.0), p(6.8, 8.0), p(3.0, 12.0)], false);
            poly(&[p(7.2, 4.0), p(11.0, 8.0), p(7.2, 12.0)], false);
            painter.line_segment([p(12.8, 3.5), p(12.8, 12.5)], stroke);
        }
        Icon::Select => {
            // Crisp NLE cursor arrow
            poly(
                &[
                    p(4.0, 2.5),
                    p(4.0, 12.5),
                    p(6.8, 9.8),
                    p(9.5, 13.5),
                    p(11.0, 12.6),
                    p(8.4, 9.0),
                    p(12.2, 8.8),
                ],
                true,
            );
        }
        Icon::Razor => {
            // Minimal razor blade / split cut
            let blade = Rect::from_min_max(p(2.6, 4.2), p(13.4, 11.8));
            painter.rect_stroke(blade, CornerRadius::same(1), stroke, StrokeKind::Middle);
            painter.line_segment([p(5.2, 8.0), p(10.8, 8.0)], stroke);
            painter.line_segment([p(8.0, 6.2), p(8.0, 9.8)], thin);
        }
        Icon::Ripple => {
            // Bracket + ripple arrow right
            poly(&[p(5.8, 3.2), p(3.2, 3.2), p(3.2, 12.8), p(5.8, 12.8)], false);
            painter.line_segment([p(6.6, 8.0), p(13.0, 8.0)], stroke);
            poly(&[p(10.4, 5.4), p(13.0, 8.0), p(10.4, 10.6)], false);
        }
        Icon::Roll => {
            // Dual-edit cut center line + opposing arrows
            painter.line_segment([p(8.0, 2.8), p(8.0, 13.2)], stroke);
            poly(&[p(5.2, 5.6), p(2.8, 8.0), p(5.2, 10.4)], false);
            poly(&[p(10.8, 5.6), p(13.2, 8.0), p(10.8, 10.4)], false);
        }
        Icon::Slip => {
            // Inner bidirectional slip arrows between clip brackets
            painter.line_segment([p(2.4, 3.2), p(2.4, 12.8)], stroke);
            painter.line_segment([p(13.6, 3.2), p(13.6, 12.8)], stroke);
            painter.line_segment([p(5.0, 8.0), p(11.0, 8.0)], stroke);
            poly(&[p(6.6, 6.2), p(4.8, 8.0), p(6.6, 9.8)], false);
            poly(&[p(9.4, 6.2), p(11.2, 8.0), p(9.4, 9.8)], false);
        }
        Icon::Slide => {
            // Clip box sliding between outer arrows
            let box_r = Rect::from_min_max(p(5.2, 4.2), p(10.8, 11.8));
            painter.rect_stroke(box_r, CornerRadius::same(1), stroke, StrokeKind::Middle);
            poly(&[p(3.8, 6.2), p(2.0, 8.0), p(3.8, 9.8)], false);
            poly(&[p(12.2, 6.2), p(14.0, 8.0), p(12.2, 9.8)], false);
        }
        Icon::Snap => {
            // Horseshoe magnet
            poly(
                &[
                    p(4.0, 3.2),
                    p(4.0, 9.2),
                    p(5.2, 12.0),
                    p(8.0, 13.0),
                    p(10.8, 12.0),
                    p(12.0, 9.2),
                    p(12.0, 3.2),
                ],
                false,
            );
            painter.line_segment([p(3.2, 5.5), p(5.2, 5.5)], stroke);
            painter.line_segment([p(10.8, 5.5), p(12.8, 5.5)], stroke);
        }
        Icon::Volume => {
            poly(
                &[p(2.5, 6.2), p(5.2, 6.2), p(8.5, 3.4), p(8.5, 12.6), p(5.2, 9.8), p(2.5, 9.8)],
                true,
            );
            poly(&[p(11.0, 5.6), p(12.2, 8.0), p(11.0, 10.4)], false);
            poly(&[p(12.8, 4.0), p(14.2, 8.0), p(12.8, 12.0)], false);
        }
        Icon::Mute => {
            poly(
                &[p(2.5, 6.2), p(5.2, 6.2), p(8.2, 3.6), p(8.2, 12.4), p(5.2, 9.8), p(2.5, 9.8)],
                true,
            );
            painter.line_segment([p(10.6, 5.8), p(14.0, 10.2)], stroke);
            painter.line_segment([p(14.0, 5.8), p(10.6, 10.2)], stroke);
        }
        Icon::Solo => {
            // Crisp headphones arch
            poly(
                &[p(3.0, 10.5), p(3.0, 7.2), p(5.2, 4.0), p(8.0, 3.2), p(10.8, 4.0), p(13.0, 7.2), p(13.0, 10.5)],
                false,
            );
            painter.rect_stroke(Rect::from_min_max(p(2.4, 9.4), p(4.8, 13.0)), CornerRadius::same(1), stroke, StrokeKind::Middle);
            painter.rect_stroke(Rect::from_min_max(p(11.2, 9.4), p(13.6, 13.0)), CornerRadius::same(1), stroke, StrokeKind::Middle);
        }
        Icon::Lock => {
            let body = Rect::from_min_max(p(3.4, 7.2), p(12.6, 13.4));
            painter.rect_stroke(body, CornerRadius::same(2), stroke, StrokeKind::Middle);
            poly(&[p(5.4, 7.2), p(5.4, 4.8), p(6.6, 3.2), p(9.4, 3.2), p(10.6, 4.8), p(10.6, 7.2)], false);
        }
        Icon::Unlock => {
            let body = Rect::from_min_max(p(3.4, 7.2), p(12.6, 13.4));
            painter.rect_stroke(body, CornerRadius::same(2), stroke, StrokeKind::Middle);
            poly(&[p(5.4, 7.2), p(5.4, 4.6), p(6.8, 3.2), p(9.6, 3.2), p(10.8, 4.6)], false);
        }
        Icon::Eye => {
            poly(&[p(2.0, 8.0), p(5.2, 4.5), p(10.8, 4.5), p(14.0, 8.0), p(10.8, 11.5), p(5.2, 11.5)], true);
            painter.circle_stroke(p(8.0, 8.0), 1.9 * s, stroke);
        }
        Icon::EyeOff => {
            poly(&[p(2.4, 8.0), p(5.6, 5.0), p(10.4, 5.0), p(13.6, 8.0)], false);
            painter.line_segment([p(3.0, 12.5), p(13.0, 3.5)], stroke);
        }
        Icon::Import => {
            // Arrow down into tray
            painter.line_segment([p(8.0, 2.5), p(8.0, 10.2)], stroke);
            poly(&[p(5.2, 7.6), p(8.0, 10.4), p(10.8, 7.6)], false);
            poly(&[p(2.8, 10.5), p(2.8, 13.2), p(13.2, 13.2), p(13.2, 10.5)], false);
        }
        Icon::Export => {
            // Arrow up out of tray
            painter.line_segment([p(8.0, 10.2), p(8.0, 2.8)], stroke);
            poly(&[p(5.2, 5.6), p(8.0, 2.8), p(10.8, 5.6)], false);
            poly(&[p(2.8, 10.2), p(2.8, 13.2), p(13.2, 13.2), p(13.2, 10.2)], false);
        }
        Icon::Folder => {
            poly(
                &[p(2.2, 4.0), p(6.2, 4.0), p(7.6, 5.6), p(13.8, 5.6), p(13.8, 12.6), p(2.2, 12.6)],
                true,
            );
        }
        Icon::Key => {
            painter.circle_stroke(p(5.4, 8.0), 2.6 * s, stroke);
            painter.line_segment([p(8.0, 8.0), p(14.0, 8.0)], stroke);
            painter.line_segment([p(11.4, 8.0), p(11.4, 10.4)], stroke);
            painter.line_segment([p(13.6, 8.0), p(13.6, 10.0)], stroke);
        }
        Icon::Undo => {
            poly(&[p(5.6, 3.8), p(2.6, 6.6), p(5.6, 9.4)], false);
            poly(&[p(3.2, 6.6), p(10.2, 6.6), p(12.6, 8.0), p(13.0, 10.4), p(11.4, 12.4), p(8.0, 12.4)], false);
        }
        Icon::Redo => {
            poly(&[p(10.4, 3.8), p(13.4, 6.6), p(10.4, 9.4)], false);
            poly(&[p(12.8, 6.6), p(5.8, 6.6), p(3.4, 8.0), p(3.0, 10.4), p(4.6, 12.4), p(8.0, 12.4)], false);
        }
        Icon::Plus => {
            painter.line_segment([p(8.0, 3.2), p(8.0, 12.8)], stroke);
            painter.line_segment([p(3.2, 8.0), p(12.8, 8.0)], stroke);
        }
        Icon::Trash => {
            painter.line_segment([p(3.0, 4.5), p(13.0, 4.5)], stroke);
            painter.line_segment([p(6.2, 2.8), p(9.8, 2.8)], stroke);
            poly(&[p(4.4, 4.5), p(5.2, 13.2), p(10.8, 13.2), p(11.6, 4.5)], false);
        }
        Icon::Metronome => {
            poly(&[p(4.0, 13.2), p(7.0, 2.8), p(9.0, 2.8), p(12.0, 13.2)], true);
            painter.line_segment([p(8.0, 11.4), p(12.8, 5.2)], stroke);
        }
        Icon::PianoRoll => {
            let box_r = Rect::from_min_max(p(2.2, 3.0), p(13.8, 13.0));
            painter.rect_stroke(box_r, CornerRadius::same(1), stroke, StrokeKind::Middle);
            painter.line_segment([p(6.0, 3.0), p(6.0, 13.0)], thin);
            painter.line_segment([p(10.0, 3.0), p(10.0, 13.0)], thin);
            painter.rect_filled(Rect::from_min_max(p(4.8, 3.2), p(7.2, 8.2)), CornerRadius::ZERO, color);
            painter.rect_filled(Rect::from_min_max(p(8.8, 3.2), p(11.2, 8.2)), CornerRadius::ZERO, color);
        }
        Icon::Sliders => {
            for (y, cx) in [(4.2, 5.8), (8.0, 10.6), (11.8, 6.8)] {
                painter.line_segment([p(2.4, y), p(13.6, y)], thin);
                painter.circle_filled(p(cx, y), 1.6 * s, color);
            }
        }
        Icon::Proxy => {
            let outer = Rect::from_min_max(p(2.2, 3.0), p(13.8, 13.0));
            let inner = Rect::from_min_max(p(8.2, 7.6), p(12.4, 11.4));
            painter.rect_stroke(outer, CornerRadius::same(2), stroke, StrokeKind::Middle);
            painter.rect_filled(inner, CornerRadius::same(1), color);
        }
        Icon::Sparkles => {
            // 4-point crisp geometric star
            poly(
                &[
                    p(8.0, 2.0),
                    p(9.6, 6.4),
                    p(14.0, 8.0),
                    p(9.6, 9.6),
                    p(8.0, 14.0),
                    p(6.4, 9.6),
                    p(2.0, 8.0),
                    p(6.4, 6.4),
                ],
                true,
            );
        }
        Icon::Brush => {
            painter.line_segment([p(12.8, 3.0), p(6.8, 9.0)], stroke);
            poly(&[p(6.8, 9.0), p(4.2, 9.6), p(2.8, 13.2), p(6.4, 11.8)], true);
        }
        Icon::Eraser => {
            poly(&[p(3.2, 10.2), p(8.8, 4.2), p(13.2, 8.4), p(8.8, 13.0), p(4.8, 13.0)], true);
            painter.line_segment([p(7.0, 13.0), p(13.4, 13.0)], thin);
        }
        Icon::Encoder => {
            // Crisp stacked queue bars + right chevron (batch transcoding icon)
            painter.line_segment([p(2.2, 4.2), p(10.0, 4.2)], stroke);
            painter.line_segment([p(2.2, 8.0), p(8.6, 8.0)], stroke);
            painter.line_segment([p(2.2, 11.8), p(10.0, 11.8)], stroke);
            poly(&[p(10.8, 5.4), p(13.8, 8.0), p(10.8, 10.6)], false);
        }
        Icon::Close => {
            painter.line_segment([p(4.0, 4.0), p(12.0, 12.0)], stroke);
            painter.line_segment([p(12.0, 4.0), p(4.0, 12.0)], stroke);
        }
        Icon::PanelLeft => {
            let r = Rect::from_min_max(p(2.2, 3.0), p(13.8, 13.0));
            painter.rect_stroke(r, CornerRadius::same(2), stroke, StrokeKind::Inside);
            painter.line_segment([p(6.2, 3.2), p(6.2, 12.8)], thin);
        }
        Icon::PanelRight => {
            let r = Rect::from_min_max(p(2.2, 3.0), p(13.8, 13.0));
            painter.rect_stroke(r, CornerRadius::same(2), stroke, StrokeKind::Inside);
            painter.line_segment([p(9.8, 3.2), p(9.8, 12.8)], thin);
        }
        Icon::Settings => {
            // Minimalist 8-tooth vector gear + inner ring
            let center = p(8.0, 8.0);
            painter.circle_stroke(center, 2.3 * s, stroke);
            painter.circle_stroke(center, 4.7 * s, thin);
            for i in 0..8 {
                let ang = (i as f32) * std::f32::consts::FRAC_PI_4;
                let (sin_a, cos_a) = ang.sin_cos();
                let a = Pos2::new(center.x + cos_a * 4.7 * s, center.y + sin_a * 4.7 * s);
                let b = Pos2::new(center.x + cos_a * 6.4 * s, center.y + sin_a * 6.4 * s);
                painter.line_segment([a, b], stroke);
            }
        }
        Icon::Move => {
            painter.line_segment([p(8.0, 2.0), p(8.0, 14.0)], stroke);
            painter.line_segment([p(2.0, 8.0), p(14.0, 8.0)], stroke);
            poly(&[p(8.0, 2.0), p(6.0, 4.2), p(10.0, 4.2)], true);
            poly(&[p(8.0, 14.0), p(6.0, 11.8), p(10.0, 11.8)], true);
            poly(&[p(2.0, 8.0), p(4.2, 6.0), p(4.2, 10.0)], true);
            poly(&[p(14.0, 8.0), p(11.8, 6.0), p(11.8, 10.0)], true);
        }
        Icon::Marquee => {
            for i in 0..3 {
                let x = 2.5 + (i as f32) * 4.2;
                painter.line_segment([p(x, 2.5), p(x + 2.4, 2.5)], stroke);
                painter.line_segment([p(x, 13.5), p(x + 2.4, 13.5)], stroke);
                painter.line_segment([p(2.5, x), p(2.5, x + 2.4)], stroke);
                painter.line_segment([p(13.5, x), p(13.5, x + 2.4)], stroke);
            }
        }
        Icon::Lasso => {
            painter.circle_stroke(p(8.0, 6.5), 4.2 * s, stroke);
            painter.line_segment([p(8.0, 10.7), p(6.5, 13.8)], stroke);
            painter.line_segment([p(6.5, 13.8), p(9.8, 14.2)], thin);
        }
        Icon::MagicWand => {
            painter.line_segment([p(3.0, 13.0), p(10.5, 5.5)], stroke);
            painter.line_segment([p(11.5, 2.0), p(11.5, 4.5)], thin);
            painter.line_segment([p(10.2, 3.2), p(12.8, 3.2)], thin);
            painter.line_segment([p(13.5, 5.5), p(13.5, 7.5)], thin);
            painter.line_segment([p(12.5, 6.5), p(14.5, 6.5)], thin);
        }
        Icon::Crop => {
            poly(&[p(4.5, 2.0), p(4.5, 11.5), p(14.0, 11.5)], false);
            poly(&[p(2.0, 4.5), p(11.5, 4.5), p(11.5, 14.0)], false);
        }
        Icon::Eyedropper => {
            painter.line_segment([p(3.0, 13.0), p(9.5, 6.5)], stroke);
            painter.line_segment([p(8.5, 4.5), p(11.5, 7.5)], stroke);
            painter.circle_stroke(p(12.0, 4.0), 1.8 * s, stroke);
        }
        Icon::Healing => {
            painter.rect_stroke(
                Rect::from_min_max(p(3.5, 5.0), p(12.5, 11.0)),
                CornerRadius::same(2),
                stroke,
                StrokeKind::Inside,
            );
            painter.circle_filled(p(6.5, 8.0), 0.7 * s, color);
            painter.circle_filled(p(9.5, 8.0), 0.7 * s, color);
        }
        Icon::CloneStamp => {
            painter.circle_stroke(p(8.0, 4.5), 2.3 * s, stroke);
            painter.line_segment([p(8.0, 6.8), p(8.0, 10.5)], stroke);
            painter.rect_stroke(
                Rect::from_min_max(p(3.0, 10.5), p(13.0, 13.5)),
                CornerRadius::same(1),
                stroke,
                StrokeKind::Inside,
            );
        }
        Icon::FillBucket => {
            poly(&[p(3.5, 7.5), p(8.0, 3.0), p(12.0, 7.0), p(7.5, 11.5)], true);
            painter.line_segment([p(12.2, 8.5), p(13.2, 12.5)], stroke);
        }
        Icon::Gradient => {
            painter.rect_stroke(
                Rect::from_min_max(p(2.5, 3.0), p(13.5, 13.0)),
                CornerRadius::same(1),
                stroke,
                StrokeKind::Inside,
            );
            painter.rect_filled(
                Rect::from_min_max(p(3.0, 3.5), p(7.5, 12.5)),
                CornerRadius::ZERO,
                color.gamma_multiply(0.55),
            );
        }
        Icon::TextTool => {
            painter.line_segment([p(3.5, 3.0), p(12.5, 3.0)], stroke);
            painter.line_segment([p(8.0, 3.0), p(8.0, 13.5)], stroke);
            painter.line_segment([p(5.8, 13.5), p(10.2, 13.5)], thin);
        }
        Icon::Hand => {
            painter.rect_stroke(
                Rect::from_min_max(p(4.5, 6.5), p(11.5, 13.5)),
                CornerRadius::same(2),
                stroke,
                StrokeKind::Inside,
            );
            for x in [5.5, 7.2, 8.9, 10.6] {
                painter.line_segment([p(x, 3.0), p(x, 6.5)], thin);
            }
        }
        Icon::Zoom => {
            painter.circle_stroke(p(7.0, 7.0), 4.0 * s, stroke);
            painter.line_segment([p(10.0, 10.0), p(13.5, 13.5)], stroke);
        }
        Icon::LayerGroup => {
            poly(&[p(2.5, 4.0), p(6.5, 4.0), p(8.0, 5.5), p(13.5, 5.5), p(13.5, 12.5), p(2.5, 12.5)], true);
        }
        Icon::AdjustLayer => {
            painter.circle_stroke(p(8.0, 8.0), 5.0 * s, stroke);
            painter.line_segment([p(8.0, 3.0), p(8.0, 13.0)], thin);
        }
        Icon::LayerMask => {
            painter.rect_stroke(
                Rect::from_min_max(p(2.5, 3.0), p(13.5, 13.0)),
                CornerRadius::same(1),
                stroke,
                StrokeKind::Inside,
            );
            painter.circle_stroke(p(8.0, 8.0), 2.5 * s, stroke);
        }
        Icon::Duplicate => {
            painter.rect_stroke(
                Rect::from_min_max(p(2.5, 5.0), p(10.5, 13.0)),
                CornerRadius::same(1),
                stroke,
                StrokeKind::Inside,
            );
            poly(&[p(5.5, 5.0), p(5.5, 2.5), p(13.5, 2.5), p(13.5, 10.5), p(10.5, 10.5)], false);
        }
        Icon::WandCutout => {
            painter.circle_stroke(p(7.0, 7.0), 3.6 * s, stroke);
            painter.line_segment([p(10.0, 10.0), p(13.5, 13.5)], stroke);
            painter.circle_filled(p(7.0, 7.0), 1.3 * s, color);
        }
    }
}

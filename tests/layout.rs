//! Public layout and easing behaviour.

use lowui::{Ease, Rect, cubic_bezier};

#[test]
fn cutting_splits_without_losing_area() {
    let mut area = Rect::new(10.0, 20.0, 300.0, 200.0);
    let top = area.cut_top(50.0);
    let left = area.cut_left(80.0);
    assert_eq!(top, Rect::new(10.0, 20.0, 300.0, 50.0));
    assert_eq!(left, Rect::new(10.0, 70.0, 80.0, 150.0));
    assert_eq!(area, Rect::new(90.0, 70.0, 220.0, 150.0));
}

#[test]
fn cutting_more_than_available_takes_everything() {
    let mut area = Rect::new(0.0, 0.0, 40.0, 30.0);
    let piece = area.cut_right(100.0);
    assert_eq!(piece.w, 40.0);
    assert_eq!(area.w, 0.0);
}

#[test]
fn shrink_never_goes_negative() {
    let r = Rect::new(0.0, 0.0, 10.0, 10.0).shrink(20.0);
    assert_eq!((r.w, r.h), (0.0, 0.0));
}

#[test]
fn contains_excludes_right_and_bottom_edges() {
    let r = Rect::new(0.0, 0.0, 10.0, 10.0);
    assert!(r.contains((0.0, 0.0)));
    assert!(!r.contains((10.0, 5.0)));
    assert!(!r.contains((5.0, 10.0)));
}

#[test]
fn touching_rects_do_not_intersect() {
    let a = Rect::new(0.0, 0.0, 10.0, 10.0);
    let b = Rect::new(10.0, 0.0, 10.0, 10.0);
    assert!(!a.intersects(&b));
    assert_eq!(a.intersect(&b), None);
    assert_eq!(a.union(&b), Rect::new(0.0, 0.0, 20.0, 10.0));
}

#[test]
fn every_ease_starts_at_0_ends_at_1_and_clamps() {
    for e in [
        Ease::Linear,
        Ease::Ease,
        Ease::EaseIn,
        Ease::EaseOut,
        Ease::EaseInOut,
        Ease::Cubic(0.1, 0.7, 0.3, 1.0),
    ] {
        assert!(e.apply(0.0).abs() < 1e-4, "{e:?} at 0");
        assert!((e.apply(1.0) - 1.0).abs() < 1e-4, "{e:?} at 1");
        assert!((e.apply(-5.0) - e.apply(0.0)).abs() < 1e-6, "{e:?} below 0");
        assert!((e.apply(5.0) - e.apply(1.0)).abs() < 1e-6, "{e:?} above 1");
    }
}

#[test]
fn ease_curves_are_monotonic() {
    for e in [Ease::Ease, Ease::EaseIn, Ease::EaseOut, Ease::EaseInOut] {
        let mut prev = 0.0;
        for i in 1..=100 {
            let v = e.apply(i as f32 / 100.0);
            assert!(v + 1e-4 >= prev, "{e:?} decreased at {i}");
            prev = v;
        }
    }
}

#[test]
fn ease_in_out_is_symmetric_at_midpoint() {
    assert!((cubic_bezier(0.42, 0.0, 0.58, 1.0, 0.5) - 0.5).abs() < 1e-3);
}

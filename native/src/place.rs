//! Where the overlay belongs on a screen.

use serde::{Deserialize, Serialize};

use crate::platform::Area;

/// Between the overlay and the edges, in points.
const GAP: f32 = 16.0;
/// How near a natural place has to be to attract the overlay, in points.
const PULL: f32 = 22.0;

/// A share of the room around the overlay: 0 is the left or the top, 1 the right or the bottom. So it fits any
/// resolution, and an overlay that grows does so away from the edge it is at.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    pub x: f32,
    pub y: f32,
}

impl Default for Place {
    fn default() -> Self {
        Self { x: 0.5, y: 1.0 }
    }
}

impl Place {
    /// The place nearest to this corner, which may be anywhere. `size` is in points.
    pub fn near((x, y): (f32, f32), size: (f32, f32), area: &Area) -> Self {
        let ((left, width), (top, height)) = room(size, area);
        let share = |at: f32, from: f32, room: f32| {
            if room > 0.0 { ((at - from) / room, PULL * area.scale / room) } else { (0.5, 0.0) }
        };
        let ((x, near_x), (y, near_y)) = (share(x, left, width), share(y, top, height));
        Self::settle((x, y), (near_x, near_y))
    }

    /// The nearest place that exists, or a natural one that is not farther than `near`. In shares of the room.
    pub fn settle((x, y): (f32, f32), near: (f32, f32)) -> Self {
        let place = Self { x: x.clamp(0.0, 1.0), y: y.clamp(0.0, 1.0) };
        // The corners and the middles of the sides.
        let natural = Self { x: (place.x * 2.0).round() / 2.0, y: (place.y * 2.0).round() / 2.0 };
        let is_middle = natural.x == 0.5 && natural.y == 0.5;
        let is_near = (place.x - natural.x).abs() <= near.0 && (place.y - natural.y).abs() <= near.1;
        if is_near && !is_middle { natural } else { place }
    }

    /// One natural place further, for the keys.
    pub fn step(self, across: i32, down: i32) -> Self {
        let next = |at: f32, step: i32| match step.signum() {
            1 => {
                if at < 0.49 {
                    0.5
                } else {
                    1.0
                }
            }
            -1 => {
                if at > 0.51 {
                    0.5
                } else {
                    0.0
                }
            }
            _ => at,
        };
        Self { x: next(self.x, across), y: next(self.y, down) }
    }

    /// The left upper corner of the overlay. `size` is in points.
    pub fn corner(self, size: (f32, f32), area: &Area) -> (i32, i32) {
        let ((left, width), (top, height)) = room(size, area);
        // Somebody may have written anything into the settings.
        let at = |from: f32, room: f32, share: f32| (from + room * share.clamp(0.0, 1.0)).round() as i32;
        (at(left, width, self.x), at(top, height, self.y))
    }
}

/// From where and how far the corner can go, across and down.
fn room(size: (f32, f32), area: &Area) -> ((f32, f32), (f32, f32)) {
    let span = |from: i32, to: i32, size: f32| {
        let free = (to - from) as f32 - size * area.scale;
        let gap = (GAP * area.scale).min(free / 2.0).max(0.0);
        (from as f32 + gap, (free - 2.0 * gap).max(0.0))
    };
    (span(area.left, area.right, size.0), span(area.top, area.bottom, size.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Area = Area { left: 0, top: 0, right: 1920, bottom: 1040, scale: 1.0 };
    /// To the left of the other one and with twice the pixels.
    const DENSE: Area = Area { left: -3840, top: -200, right: 0, bottom: 1880, scale: 2.0 };
    const SMALL: (f32, f32) = (148.0, 40.0);
    const LARGE: (f32, f32) = (300.0, 60.0);

    #[test]
    fn begins_at_the_bottom_in_the_middle() {
        assert_eq!(Place::default().corner(LARGE, &AREA), (810, 964));
        assert_eq!(Place::default().corner(LARGE, &DENSE), (-2220, 1728));
    }

    #[test]
    fn grows_away_from_its_edge() {
        let right = Place { x: 1.0, y: 1.0 };
        for size in [SMALL, LARGE] {
            let (x, y) = right.corner(size, &AREA);
            assert_eq!((x as f32 + size.0, y as f32 + size.1), (1904.0, 1024.0));
        }
        assert_eq!(Place { x: 0.0, y: 0.0 }.corner(LARGE, &AREA), (16, 16));
    }

    #[test]
    fn comes_back_to_where_it_was_left() {
        for corner in [(300.0, 500.0), (1200.0, 47.0), (16.0, 700.0)] {
            let place = Place::near(corner, LARGE, &AREA);
            assert_eq!(place.corner(LARGE, &AREA), (corner.0 as i32, corner.1 as i32));
        }
    }

    #[test]
    fn natural_places_attract_it() {
        assert_eq!(Place::near((822.0, 950.0), LARGE, &AREA), Place::default());
        assert_eq!(Place::near((30.0, 5.0), LARGE, &AREA), Place { x: 0.0, y: 0.0 });
        assert_eq!(Place::near((1595.0, 480.0), LARGE, &AREA), Place { x: 1.0, y: 0.5 });
        // Too far from the middle of the side, and nothing attracts in the middle of the screen.
        assert_ne!(Place::near((840.0, 964.0), LARGE, &AREA), Place::default());
        assert_eq!(Place::near((811.0, 491.0), LARGE, &AREA).corner(LARGE, &AREA), (811, 491));
    }

    #[test]
    fn keys_go_from_one_natural_place_to_the_next() {
        let place = Place { x: 0.3, y: 1.0 };
        assert_eq!(place.step(1, 0), Place { x: 0.5, y: 1.0 });
        assert_eq!(place.step(1, 0).step(1, 0).step(1, 0), Place { x: 1.0, y: 1.0 });
        assert_eq!(place.step(-1, -1), Place { x: 0.0, y: 0.5 });
    }

    #[test]
    fn never_leaves_the_screen() {
        for area in [AREA, DENSE, Area { left: 0, top: 0, right: 200, bottom: 50, scale: 1.0 }] {
            for corner in [(-9000.0, -9000.0), (9000.0, 9000.0), (-9000.0, 9000.0)] {
                let (x, y) = Place::near(corner, SMALL, &area).corner(SMALL, &area);
                assert!(x >= area.left && x as f32 + SMALL.0 * area.scale <= area.right as f32, "{x} {area:?}");
                assert!(y >= area.top && y as f32 + SMALL.1 * area.scale <= area.bottom as f32, "{y} {area:?}");
            }
        }
        assert_eq!(Place { x: 7.0, y: -3.0 }.corner(SMALL, &AREA), (1756, 16));
    }
}

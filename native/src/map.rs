//! The screens of this computer, drawn small in the settings to put the overlay somewhere.

use crate::place::Place;
use crate::platform::{Area, Screen};
use crate::{App, LightMove, ScreenPart};
use slint::{ModelRc, VecModel};

/// How near a natural place has to be to attract the light, in points of the map.
const PULL: f32 = 6.0;

/// In shares of the map, from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Part {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Somebody moves the light on the map. In points.
#[derive(Debug, Clone, Copy)]
pub struct Move {
    /// Where its left upper corner would be.
    pub corner: (f32, f32),
    pub light: (f32, f32),
    pub map: (f32, f32),
    /// Between the light and the edge of a screen.
    pub gap: f32,
}

impl From<LightMove> for Move {
    fn from(to: LightMove) -> Self {
        Self {
            corner: (to.x, to.y),
            light: (to.light_width, to.light_height),
            map: (to.map_width, to.map_height),
            gap: to.gap,
        }
    }
}

#[derive(Debug, Default)]
pub struct Map {
    /// Width by height.
    pub aspect: f32,
    /// Every screen, and the part of it between the bars of the system.
    pub screens: Vec<(Part, Part)>,
}

impl Map {
    pub fn of(screens: &[Screen]) -> Self {
        let all = || screens.iter().map(|screen| screen.bounds);
        let (Some(left), Some(top), Some(right), Some(bottom)) = (
            all().map(|area| area.left).min(),
            all().map(|area| area.top).min(),
            all().map(|area| area.right).max(),
            all().map(|area| area.bottom).max(),
        ) else {
            return Self::default();
        };
        let (width, height) = ((right - left).max(1) as f32, (bottom - top).max(1) as f32);
        let part = |area: &Area| Part {
            x: (area.left - left) as f32 / width,
            y: (area.top - top) as f32 / height,
            width: (area.right - area.left) as f32 / width,
            height: (area.bottom - area.top) as f32 / height,
        };
        Self {
            aspect: width / height,
            screens: screens.iter().map(|screen| (part(&screen.bounds), part(&screen.area))).collect(),
        }
    }

    pub fn show(&self, screens: &[Screen], app: &App) {
        let parts = screens.iter().zip(&self.screens).map(|(screen, (all, free))| {
            // Windows has only names like this one, but shows the numbers in its settings.
            let number = screen.id.strip_prefix(r"\\.\DISPLAY").and_then(|number| number.parse().ok());
            ScreenPart {
                x: all.x,
                y: all.y,
                width: all.width,
                height: all.height,
                free_x: free.x,
                free_y: free.y,
                free_width: free.width,
                free_height: free.height,
                name: if number.is_some() { "".into() } else { screen.id.as_str().into() },
                number: number.unwrap_or_default(),
            }
        });
        let parts: Vec<ScreenPart> = parts.collect();
        app.set_map_aspect(self.aspect);
        app.set_narrowest(parts.iter().map(|part| part.free_width).fold(1.0, f32::min));
        app.set_screens(ModelRc::new(VecModel::from(parts)));
    }

    /// The screen under the middle of the light, or the nearest, and the place on it.
    pub fn follow(&self, to: Move) -> Option<(usize, Place)> {
        let middle = |corner: f32, light: f32, map: f32| (corner + light / 2.0) / map;
        let x = middle(to.corner.0, to.light.0, to.map.0);
        let y = middle(to.corner.1, to.light.1, to.map.1);
        let distance = |part: &Part| {
            let past = |at: f32, from: f32, length: f32| (from - at).max(at - from - length).max(0.0);
            (past(x, part.x, part.width) * to.map.0).hypot(past(y, part.y, part.height) * to.map.1)
        };
        let nearest = self.screens.iter().enumerate();
        let (index, (_, free)) = nearest.min_by(|(_, (a, _)), (_, (b, _))| distance(a).total_cmp(&distance(b)))?;
        let share = |corner: f32, from: f32, length: f32, light: f32, map: f32| {
            let room = length * map - 2.0 * to.gap - light;
            if room > 0.0 { ((corner - from * map - to.gap) / room, PULL / room) } else { (0.5, 0.0) }
        };
        let (x, near_x) = share(to.corner.0, free.x, free.width, to.light.0, to.map.0);
        let (y, near_y) = share(to.corner.1, free.y, free.height, to.light.1, to.map.1);
        Some((index, Place::settle((x, y), (near_x, near_y))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(left: i32, top: i32, width: i32, height: i32) -> Screen {
        let bounds = Area { left, top, right: left + width, bottom: top + height, scale: 1.0 };
        Screen { id: left.to_string(), bounds, area: Area { bottom: bounds.bottom - 40, ..bounds }, is_front: false }
    }

    fn to(x: f32, y: f32) -> Move {
        Move { corner: (x, y), light: (40.0, 12.0), map: (300.0, 100.0), gap: 4.0 }
    }

    #[test]
    fn keeps_the_arrangement() {
        // An upright one to the left, above the zero of the system.
        let map = Map::of(&[screen(0, 0, 1920, 1080), screen(-1080, -420, 1080, 1920)]);
        assert_eq!(map.aspect, 3000.0 / 1920.0);
        assert_eq!(map.screens[1].0, Part { x: 0.0, y: 0.0, width: 0.36, height: 1.0 });
        assert_eq!(map.screens[0].0, Part { x: 0.36, y: 420.0 / 1920.0, width: 0.64, height: 1080.0 / 1920.0 });
        assert!(map.screens[0].1.height < map.screens[0].0.height);
        assert!(Map::of(&[]).follow(to(0.0, 0.0)).is_none());
    }

    #[test]
    fn the_light_goes_to_the_screen_under_it() {
        let map = Map::of(&[screen(0, 0, 1000, 1000), screen(1000, 0, 2000, 1000)]);
        assert_eq!(map.follow(to(30.0, 81.0)), Some((0, Place { x: 0.5, y: 1.0 })));
        assert_eq!(map.follow(to(178.0, 78.0)), Some((1, Place { x: 0.5, y: 1.0 })));
        assert_eq!(map.follow(to(900.0, -900.0)), Some((1, Place { x: 1.0, y: 0.0 })));
        let (index, place) = map.follow(to(130.0, 40.0)).unwrap();
        assert_eq!(index, 1);
        assert!(place.x > 0.0 && place.x < 0.5 && place.y > 0.0 && place.y < 0.5, "{place:?}");
    }

    #[test]
    fn a_screen_smaller_than_the_light_is_no_trouble() {
        let map = Map::of(&[screen(0, 0, 100, 1000), screen(100, 0, 9000, 1000)]);
        assert_eq!(map.follow(to(-20.0, 0.0)), Some((0, Place { x: 0.5, y: 0.0 })));
    }
}

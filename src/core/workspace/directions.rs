use std::time::Duration;

pub const HOLD_AFTER: Duration = Duration::from_millis(180);
pub const TAP_SLOP: f64 = 8.0;
pub const DIAMETER: i32 = 384;
const HUB_RADIUS: f64 = 44.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    East,
    SouthEast,
    South,
    SouthWest,
    West,
    NorthWest,
    North,
    NorthEast,
}

impl Direction {
    const CLOCKWISE: [Self; 8] = [
        Self::East,
        Self::SouthEast,
        Self::South,
        Self::SouthWest,
        Self::West,
        Self::NorthWest,
        Self::North,
        Self::NorthEast,
    ];

    pub const GRID: [Self; 8] = [
        Self::NorthWest,
        Self::North,
        Self::NorthEast,
        Self::West,
        Self::East,
        Self::SouthWest,
        Self::South,
        Self::SouthEast,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn label(self) -> &'static str {
        ["右", "右下", "下", "左下", "左", "左上", "上", "右上"][self.index()]
    }

    pub fn icon_path(self) -> &'static str {
        [
            "M 2 7 H 12 M 8 3 L 12 7 L 8 11",
            "M 3 3 L 11 11 M 11 5 V 11 H 5",
            "M 7 2 V 12 M 3 8 L 7 12 L 11 8",
            "M 11 3 L 3 11 M 3 5 V 11 H 9",
            "M 12 7 H 2 M 6 3 L 2 7 L 6 11",
            "M 11 11 L 3 3 M 3 9 V 3 H 9",
            "M 7 12 V 2 M 3 6 L 7 2 L 11 6",
            "M 3 11 L 11 3 M 11 9 V 3 H 5",
        ][self.index()]
    }

    /// Coordinates are fractions of the diameter, relative to the upper left.
    pub fn hit(x: f64, y: f64) -> Option<Self> {
        let (x, y) = (x - 0.5, y - 0.5);
        if !(HUB_RADIUS / f64::from(DIAMETER)..=0.5).contains(&x.hypot(y)) {
            return None;
        }
        let angle = y.atan2(x).to_degrees();
        Some(Self::CLOCKWISE[((angle + 22.5).rem_euclid(360.0) / 45.0) as usize % 8])
    }

    pub fn grid_index(self) -> usize {
        Self::GRID
            .iter()
            .position(|&d| d == self)
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Pending,
    Center,
    Selecting(Direction),
}

impl Phase {
    pub fn at(age: Duration, moved: f64, x: f64, y: f64) -> Self {
        if age < HOLD_AFTER {
            return Self::Pending;
        }
        // A clamped wheel at the screen edge must not select on a stationary press.
        if moved < TAP_SLOP {
            return Self::Center;
        }
        Direction::hit(x, y).map_or(Self::Center, Self::Selecting)
    }

    pub fn release(self, latest: Self) -> Option<Direction> {
        match self {
            Self::Selecting(direction) if latest == self => Some(direction),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Direction::*, *};

    #[test]
    fn only_a_held_and_highlighted_sector_can_fire() {
        let early = Phase::at(HOLD_AFTER - Duration::from_millis(1), 80.0, 0.9, 0.5);
        let east = Phase::at(HOLD_AFTER, 80.0, 0.9, 0.5);
        assert_eq!(early, Phase::Pending);
        assert_eq!(Phase::at(HOLD_AFTER, 0.0, 0.9, 0.5), Phase::Center);
        assert_eq!(east.release(east), Some(East));
        assert_eq!(early.release(east), None);
        assert_eq!(east.release(Phase::Selecting(South)), None);
        assert_eq!(east.release(Phase::Center), None);
        assert_eq!(Direction::hit(0.6, 0.5), None);
        assert_eq!(Direction::hit(0.9, 0.9), None);
        for (index, direction) in Direction::CLOCKWISE.iter().enumerate() {
            let angle = index as f64 * std::f64::consts::FRAC_PI_4;
            assert_eq!(
                Direction::hit(0.5 + 0.32 * angle.cos(), 0.5 + 0.32 * angle.sin()),
                Some(*direction)
            );
        }
    }
}

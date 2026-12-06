use serde::{Deserialize, Serialize};

/// 12-button SNES joypad state for deterministic simulation & input replay.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Joypad {
    pub a: bool,
    pub b: bool,
    pub x: bool,
    pub y: bool,
    pub l: bool,
    pub r: bool,
    pub start: bool,
    pub select: bool,
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
}

impl Joypad {
    pub fn any_confirm(&self) -> bool {
        self.a || self.start
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct InputState {
    pub held: Joypad,
    pub prev: Joypad,
}

impl InputState {
    pub fn update(&mut self, next: Joypad) {
        self.prev = self.held;
        self.held = next;
    }

    pub fn just_pressed_a(&self) -> bool { self.held.a && !self.prev.a }
    pub fn just_pressed_b(&self) -> bool { self.held.b && !self.prev.b }
    pub fn just_pressed_x(&self) -> bool { self.held.x && !self.prev.x }
    pub fn just_pressed_y(&self) -> bool { self.held.y && !self.prev.y }
    pub fn just_pressed_start(&self) -> bool { self.held.start && !self.prev.start }
    pub fn just_pressed_up(&self) -> bool { self.held.up && !self.prev.up }
    pub fn just_pressed_down(&self) -> bool { self.held.down && !self.prev.down }
    pub fn just_pressed_left(&self) -> bool { self.held.left && !self.prev.left }
    pub fn just_pressed_right(&self) -> bool { self.held.right && !self.prev.right }
    pub fn just_pressed_select(&self) -> bool { self.held.select && !self.prev.select }
}

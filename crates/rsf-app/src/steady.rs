//! Steady clicks for SteamVR's laser mouse.
//!
//! egui turns a press into a drag after 6 points of movement, and a
//! controller laser wobbles more than that during a trigger pull (very
//! much so on the Steam Frame's controllers), so clicks got lost. While
//! the button is held, the pointer stays pinned at the press point until
//! the laser leaves [`SLOP`]; then it's a genuine drag. Same idea as
//! RSOverlay's laser (`DRAG_SLOP`).

/// Points the laser may wander during a click.
pub const SLOP: f32 = 24.0;

#[derive(Debug, Default)]
pub struct Steady {
    /// Where the button went down, while it's held and still a click.
    pinned: Option<egui::Pos2>,
}

impl Steady {
    /// Turn one laser event into the events egui should see.
    pub fn on_move(&mut self, pos: egui::Pos2) -> Option<egui::Event> {
        if let Some(p) = self.pinned {
            if p.distance(pos) <= SLOP {
                return None; // still a click: hold still
            }
            self.pinned = None; // a real drag
        }
        Some(egui::Event::PointerMoved(pos))
    }

    pub fn on_button(&mut self, pos: egui::Pos2, pressed: bool) -> Vec<egui::Event> {
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        if pressed {
            self.pinned = Some(pos);
            vec![egui::Event::PointerMoved(pos), button(pos, true)]
        } else {
            // Release where it was pressed if it never left the slop.
            let at = self.pinned.take().unwrap_or(pos);
            vec![egui::Event::PointerMoved(at), button(at, false)]
        }
    }

    pub fn on_leave(&mut self) -> egui::Event {
        self.pinned = None;
        egui::Event::PointerGone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wobbly_click_stays_a_click() {
        let mut s = Steady::default();
        let down = s.on_button(egui::pos2(100.0, 100.0), true);
        assert_eq!(down.len(), 2);
        // 15 pt of wobble while held: swallowed.
        assert!(s.on_move(egui::pos2(112.0, 109.0)).is_none());
        // Released 15 pt away: lands on the press point.
        let up = s.on_button(egui::pos2(112.0, 109.0), false);
        assert_eq!(
            up[1],
            egui::Event::PointerButton {
                pos: egui::pos2(100.0, 100.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default()
            }
        );
    }

    #[test]
    fn a_long_move_is_a_drag() {
        let mut s = Steady::default();
        s.on_button(egui::pos2(100.0, 100.0), true);
        assert!(
            s.on_move(egui::pos2(160.0, 100.0)).is_some(),
            "past the slop: moves go through"
        );
        assert!(
            s.on_move(egui::pos2(162.0, 100.0)).is_some(),
            "and keep going through"
        );
        let up = s.on_button(egui::pos2(170.0, 100.0), false);
        assert!(
            matches!(up[1], egui::Event::PointerButton { pos, .. } if pos == egui::pos2(170.0, 100.0))
        );
    }

    #[test]
    fn hovering_moves_freely() {
        let mut s = Steady::default();
        assert!(s.on_move(egui::pos2(1.0, 1.0)).is_some());
        assert_eq!(s.on_leave(), egui::Event::PointerGone);
    }
}

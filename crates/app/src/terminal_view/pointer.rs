//! The mouse over the grid: wheel scrolling, text selection, and reports to programs that
//! track the mouse.

use gpui_kit::{
    Context, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    ScrollDelta, ScrollEvent, Window,
};
use term_core::alacritty_terminal::grid::Scroll;
use term_core::alacritty_terminal::index::{Column, Line, Point as GridPoint, Side};
use term_core::alacritty_terminal::selection::SelectionType;
use workspace_model::{Platform, WheelScroll, notch_lines};

use super::TerminalView;
use crate::mouse::{self, Cell, MouseAction, ReportButton, WheelAction};

#[derive(Default)]
pub(super) struct PointerState {
    wheel: WheelScroll,
    selecting: bool,
    /// Buttons whose press was reported to the program and not yet released, in press order:
    /// their releases are reported too, and drags with the last one.
    reported_buttons: Vec<ReportButton>,
    /// Last cell a motion report was sent for, so motion is reported once per cell.
    last_motion_cell: Option<Cell>,
    /// Last cell any report was sent for: where [`TerminalView::release_pointer`] releases.
    last_report_cell: Option<Cell>,
}

impl TerminalView {
    pub(super) fn on_scroll(
        &mut self,
        event: &ScrollEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(geometry) = self.geometry else {
            return;
        };
        let lines = match event.delta {
            ScrollDelta::Lines(delta) => notch_lines(delta.y, Platform::CURRENT),
            ScrollDelta::Pixels(delta) => f32::from(delta.y) / f32::from(geometry.line_height),
        };
        let whole = self.pointer.wheel.add(lines);
        if whole == 0 {
            return;
        }

        let Some((cell, _)) = self.viewport_cell(event.position) else {
            return;
        };
        match mouse::wheel_action(whole, cell, &event.modifiers, self.mode()) {
            WheelAction::Program(bytes) => self.session.write(bytes),
            WheelAction::Scrollback(lines) => self.scroll_scrollback(Scroll::Delta(lines), cx),
        }
        cx.notify();
        cx.stop_propagation();
    }

    /// The visible cell under `position`, clamped to the grid, and which half of it was hit.
    fn viewport_cell(&self, position: Point<Pixels>) -> Option<(Cell, Side)> {
        let geometry = self.geometry?;
        let cell_width = f32::from(geometry.cell_width);
        let line_height = f32::from(geometry.line_height);
        let x = f32::from(position.x - geometry.origin.x).max(0.0);
        let y = f32::from(position.y - geometry.origin.y).max(0.0);
        let column = ((x / cell_width) as usize).min(geometry.columns.saturating_sub(1));
        let line = ((y / line_height) as usize).min(geometry.lines.saturating_sub(1));
        let side = if x - column as f32 * cell_width < cell_width / 2.0 {
            Side::Left
        } else {
            Side::Right
        };
        Some((Cell { column, line }, side))
    }

    fn grid_point(&self, position: Point<Pixels>) -> Option<(GridPoint, Side)> {
        let (cell, side) = self.viewport_cell(position)?;
        let display_offset = self.session.display_offset();
        Some((
            GridPoint::new(
                Line(cell.line as i32 - display_offset as i32),
                Column(cell.column),
            ),
            side,
        ))
    }

    fn send_mouse_report(
        &mut self,
        button: ReportButton,
        action: MouseAction,
        position: Point<Pixels>,
        modifiers: &Modifiers,
    ) {
        let Some((cell, _)) = self.viewport_cell(position) else {
            return;
        };
        self.send_cell_report(button, action, cell, modifiers);
    }

    fn send_cell_report(
        &mut self,
        button: ReportButton,
        action: MouseAction,
        cell: Cell,
        modifiers: &Modifiers,
    ) {
        if action == MouseAction::Motion {
            if self.pointer.last_motion_cell == Some(cell) {
                return;
            }
            self.pointer.last_motion_cell = Some(cell);
        }
        self.pointer.last_report_cell = Some(cell);
        if let Some(bytes) = mouse::report(button, action, cell, modifiers, self.mode()) {
            self.session.write(bytes);
        }
    }

    /// The view stops getting the mouse (its tab is hidden, maybe with a button held): report
    /// the release of each button the program saw pressed, where the last report was, and end
    /// a selection being dragged, so nothing stays held when the tab shows again.
    pub(super) fn release_pointer(&mut self) {
        let held = std::mem::take(&mut self.pointer.reported_buttons);
        if let Some(cell) = self.pointer.last_report_cell {
            for button in held {
                self.send_cell_report(button, MouseAction::Release, cell, &Modifiers::default());
            }
        }
        self.pointer.selecting = false;
        self.pointer.last_motion_cell = None;
    }

    pub(super) fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        self.close_history_popup(cx);
        self.context_menu.cancel_opening();
        // A link takes the click before the program's mouse reports and the selection.
        if self.open_clicked_link(event, cx) {
            return;
        }
        let Some(button) = ReportButton::from_gpui(event.button) else {
            return;
        };
        if mouse::is_reporting_to_program(self.mode(), &event.modifiers) {
            self.send_mouse_report(button, MouseAction::Press, event.position, &event.modifiers);
            self.pointer.reported_buttons.retain(|held| *held != button);
            self.pointer.reported_buttons.push(button);
            return;
        }
        match event.button {
            MouseButton::Left => self.start_selection(event, cx),
            #[cfg(target_os = "linux")]
            MouseButton::Middle => {
                let text = cx.read_from_primary().and_then(|item| item.text());
                // After this click: GPUI gives a clicked element the focus once its handlers
                // ran, which would take it back from the paste question's dialog.
                let view = cx.entity();
                window.defer(cx, move |window, cx| {
                    view.update(cx, |view, cx| view.paste(text, window, cx));
                });
            }
            // Keeps the selection, for the menu's Copy.
            MouseButton::Right => self.request_context_menu(event.position, window, cx),
            _ => {}
        }
    }

    fn start_selection(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some((point, side)) = self.grid_point(event.position) else {
            return;
        };
        let selection_type = match event.click_count {
            2 => SelectionType::Semantic,
            3.. => SelectionType::Lines,
            _ => SelectionType::Simple,
        };
        self.session.start_selection(selection_type, point, side);
        self.pointer.selecting = true;
        cx.notify();
    }

    pub(super) fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.pointer.reported_buttons.is_empty()
            || mouse::is_reporting_to_program(self.mode(), &event.modifiers)
        {
            let button = self
                .pointer
                .reported_buttons
                .last()
                .copied()
                .unwrap_or(ReportButton::None);
            self.send_mouse_report(
                button,
                MouseAction::Motion,
                event.position,
                &event.modifiers,
            );
            return;
        }
        if !self.pointer.selecting || event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let Some((point, side)) = self.grid_point(event.position) else {
            return;
        };
        self.session.update_selection(point, side);
        cx.notify();
    }

    pub(super) fn on_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reported = ReportButton::from_gpui(event.button).and_then(|button| {
            let held = &mut self.pointer.reported_buttons;
            let index = held.iter().position(|held| *held == button)?;
            Some(held.remove(index))
        });
        if let Some(button) = reported {
            self.send_mouse_report(
                button,
                MouseAction::Release,
                event.position,
                &event.modifiers,
            );
            return;
        }
        if !self.pointer.selecting || event.button != MouseButton::Left {
            return;
        }
        self.pointer.selecting = false;
        super::write_primary(self.session.finish_selection(), cx);
        cx.notify();
    }
}

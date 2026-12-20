---
status: accepted (built)
---

# Accessibility: keyboard, screen-reader labels and contrast

Ported from Open Bass Pedalboard's ADR 0068 and the Open Flanger port.

- **Keyboard:** Tab reaches every control. A focused knob shows a ring and turns by 1% on an arrow key, 10% on Page Up or Down, a tenth as far with Shift. The knob keeps the arrow keys, so they don't move the focus: `set_focus_lock_filter` is set while the knob has focus. (Without it, egui moved focus with the arrows, which the Open Flanger port found.) Space and Enter click the buttons, and the cabinet's choice is an egui combo box that the arrows also use.
- **Screen-reader labels:** each knob gives egui its name and value. **Nothing reaches the operating system yet:** egui's accessibility tree needs a bridge into the host's window that nice-plug and baseview don't have.
- **Contrast:** the dim grey for axis text and captions is 136 (was 80), so it passes WCAG AA 4.5:1 on every panel. `text_colours_pass_contrast_on_every_panel` checks the text colours.
- **Colour vision:** no colour was changed. Left and right are told apart by line weight and by the dot against the ring.

## Not built

The screen-reader bridge (per OS, its own decision) and a text-size setting.

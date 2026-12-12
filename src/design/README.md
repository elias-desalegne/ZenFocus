# ZenFocus Design Kit

## Direction
Calm, dark-glass Windows 11 utility designed to complement translucent apps (such as Folio) without competing with them.

## Tokens & Surfaces
- Defined in `tokens.css`.
- Base shell uses Windows 11 Acrylic (`apply_acrylic`) backed by a `0.62` dark-navy scrim (`--bg-glass`) so text stays legible over any desktop background.
- Primary text (`0.96`), secondary (`0.78`), muted (`0.56`).

## Controls & Shapes
- Interactive controls (buttons, segmented cards, inputs, chips) use `8px` corners (`--radius-control`).
- Status indicators (`Active`, `Paused`) use pill badges (`--radius-pill`) so pills always mean status rather than clickable actions.
- State is communicated via color + icon + text without changing font weight across states.

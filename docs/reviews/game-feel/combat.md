# Combat feel report (#1764)

`cargo run -p mmorpg-client-model --example combat-feel-report`, from `content/feel/combat.json`.

## Input to impact

Ticks on the zone's own clock, a press made just before a tick; add the round trip for hosted play.

| Action | Start | First blow |
| --- | --- | --- |
| Warden standing sword strike | 1 ticks (17 ms) | 16 ticks (267 ms) |
| Rogue Sinister Strike (instant) | 1 ticks (17 ms) | 1 ticks (17 ms) |
| Cleric Smite (2 s cast, 8 m) | 1 ticks (17 ms) | 134 ticks (2233 ms) |

## The predicted start

When a pressed Smite shows its cast bar and clip on the client. The prediction is the shared client model's (`ability_start`), fed the zone's own projection; without it the client waits for the zone's start to come back.

| Round trip | Predicted | Without prediction |
| --- | --- | --- |
| 0 ms | 17 ms | 17 ms |
| 50 ms | 17 ms | 67 ms |
| 100 ms | 17 ms | 117 ms |
| 150 ms | 17 ms | 167 ms |

## Queued input

A second Sinister Strike pressed shortly before the 1500 ms global cooldown ends: how late it fires after the end. The queue window is 24 ticks (400 ms). A refused press (outside the window, or without one) is pressed again every 100 ms (6 ticks).

Each row averages the six presses 0–83 ms apart that start there, so every phase of the 100 ms re-press is counted: mean and worst lateness.

| Pressed before the end | With the queue | Without (re-pressed) |
| --- | --- | --- |
| 500–583 ms | +0 ms (worst +0) | +42 ms (worst +83) |
| 317–400 ms | +0 ms (worst +0) | +42 ms (worst +83) |
| 200–283 ms | +0 ms (worst +0) | +42 ms (worst +83) |
| 100–183 ms | +0 ms (worst +0) | +42 ms (worst +83) |
| 17–100 ms | +0 ms (worst +0) | +42 ms (worst +83) |

## Melee forgiveness

A Warden's standing sword strike at a wolf: the widest angle off the facing it meets the wolf at 1.5 m, and the farthest straight ahead (wolf centre, 5 cm steps). Magnetism 10.0°, reach tolerance 10 cm.

| | Exact trace | Forgiven |
| --- | --- | --- |
| Widest angle | 31° | 43° |
| Farthest reach | 210 cm | 225 cm |

## Hit-stop and feedback

Presentation only. Hit-stop 33–67 ms (2–4 frames at 60 Hz), lightest weapon to heaviest; impact flash 320 ms; camera kick 5 cm and recoil 12 cm for the heaviest blow, settling over 160 ms; heavy hits +3.0 dB, light -3.0 dB. Reduced motion shows none of the motion.


## How the defaults were chosen

- **Queue window 400 ms.** Long enough that a press made while the previous swing's or cast's last moments still
  play fires on the first tick it may (the table above: +0 ms where a refused and re-pressed input lands 42 ms late on
  average, 83 ms at worst), short enough that a press made well before the end is still refused and heard as one.
  It holds behind the global cooldown, a running cast or channel, and the ability's own cooldown; an action-graph
  follow-up (Shield Bash after a slash) keeps its own window. The latest queued press wins.
- **Magnetism 10°, reach tolerance 10 cm.** The smallest values that close the visible gap between a blade drawn
  grazing a wolf and the traced slash missing it: the arc a standing sword strike covers at 1.5 m grows from 31° to
  43° either side, its reach from 210 to 225 cm. A missing blade only turns toward one body at a time and traces
  again against that body's own hurt volumes (#1692, #1718); it never strikes past the turn or the tolerance.
- **Hit-stop 2–4 frames.** The issue's range: a dagger's or a fist's blow holds 33 ms, a great weapon's 67 ms (it was
  50–90 ms). Kick, recoil, settle and flash keep their #900 values, now as data.
- **Sounds ±3 dB.** A mace's or a great weapon's hit louder, a dagger's, a bow's or a fist's quieter; a sword's and a
  creature's stay the bundle's.

Determinism and authority are unchanged: the queue holds the press among the canonical pending intents (no new
state, no layout change), and forgiveness is a pure function of the tick's positions. Only the authored zones fight
by these rules; content built in code (tests, scenarios' arenas) keeps the exact behaviour unless it names them.

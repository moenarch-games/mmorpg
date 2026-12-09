# #1817 sword contact evidence

WebGL 2 Pages build, `?scenario=sandbox-spar&debug&hitboxes`, hit/hurt volumes on, a fixed camera beside the viewer.
Each clip: a three-strike chain plus two directed cuts, first with stick figures, then with models, against the idle sparring partner (`spar`) and a boar (`boar`).

- `before-*-realtime.mp4`: main before #1817 (real time).
- `after-*-realtime.mp4`: this branch, real time.
- `after-*-slowmo.mp4`: this branch, the page clock stepped 1/60 s per captured frame (slow motion).
- `sheets/`: slow-motion contact sheets (frames 8 to 23 of a strike). The flash, sparks and streak sit where the blade tip meets the struck hurt volume, the trail follows the drawn blade, and the sandbox keeps a dot and cut line per landed blow (e.g. on the boar's head).

Not covered: a slow-motion before video (the before clips are real time only). The directed cuts come from a coarse scripted mouse drag and were not checked frame by frame.

# Stored baselines for worlds without a database

Status: accepted (owner decision 2026-12-26: "start the baseline fix"). Applies to the hosts without PostgreSQL that save a world: Host World, the development/LAN character host and the open host with `MMORPG_RECOVERY_DIR`. The PostgreSQL hosts keep [ADR 0023](0023-hot-zone-state-cold-database.md).

## Context

These hosts saved a world as game-server's recovery bundle: every tick and every input since the world's first tick, written at a graceful stop, and replayed whole at the next start. So the start took longer the older the world was. At about 0.35 ms a tick, a world of roughly half an hour needed longer than the 30 s the launcher waits for, and could then no longer be started from the game. The bundle and the running host's memory grew by about 170 KB a minute without a bound. And because serving consumes the bundle, a host that crashed or was killed had nothing saved at all.

## Decision

### What is stored

While it runs, the host stores its whole zone set in files of its own. Each file is one game-server recovery image per zone: a **baseline** (the zone's exact state at one tick) and the inputs accepted after it. Two rhythms:

- **Every second** a session is in the world, with the pass that saves the characters (every ten seconds while nobody is there), the host writes a file up to the last completed tick. It copies the runtime's in-memory history for that, which costs the tick less than a new baseline.
- **Every ten seconds** it moves to a new baseline with `LiveMatchHost::checkpoint`, which also starts the runtime's in-memory history again. So a start replays at most about ten seconds, and neither the host's memory nor the bundle of a graceful stop grows with the age of the world. It does so earlier when many inputs arrive (8,000 records).

A file is `<recovery>.baselines/<sequence>.baseline`, beside the recovery directory, which game-server owns whole. It holds a header, the images and a SHA-256 over everything, and is written under another name, synced and renamed. The **two newest** stay, and the newest one known to load.

### Only a state that restores may end a history

A live zone can be in a state that its own snapshot does not restore from: until #2006 a Necromancer with four skeletons could raise a fifth minion from a corpse, which the zone played on with and `from_snapshot` refused. A baseline of that state would be written without an error and lose the world. So before the host moves to a new baseline it restores the current state into a spare zone, off the tick, and compares it. If that fails, the older baseline and every input after it stay, the host goes on storing them each second and logs why, and it tries again ten seconds later. A replay goes through such a state like the live zone did. The new file is read back and restored as well before the older ones go, because a tick may lie between the check and the baseline.

One case is not covered: a world that is in such a state right after its old full history was loaded has no baseline to continue from. Its start keeps the old history, but what happens then cannot be stored until the state passes; the host warns of it.

### Start

The host tries the saved states from the newest to the oldest and continues from the first that loads: the bundle, then the baselines. It says in its log when that is not the newest one. When nothing loads, everything stays where it was and the start fails as an unrecoverable world (#1600). A saved world is never replaced by a fresh one.

What loaded is stored as a new baseline, read back and restored before the host serves, because serving consumes the bundle. If it cannot be stored, for example on a full disk, the host does not start.

A bundle written before baselines is loaded the same way: its history is replayed once, its last state becomes the first baseline, and only then is the bundle consumed. The history before a kept baseline leaves the save (owner decision). The launcher's limit of 30 s now counts from the host's last sign of life, so this one long start is not given up.

### Characters and the world go back together

The character store is separate from the world and must not run ahead of it, or a crash would leave an item both in a bag and on the ground. Each pass reads the characters, then stores the world, and only then writes the characters. The newest file is then never older than the store: after a crash the restored world writes its characters, as after a graceful stop. A logout is answered after the same pass, so it stands.

A file can still be older than the store, when a newer one is damaged or none could be written for a while. Each file therefore names the store revision of every character in it; its own pass writes at most one more. A character the store moved further has its session ended at the first tick (ADR 0023's rule), and its next login reads the store. Its record is never taken back. The world around it is, by the age of that file, as under ADR 0023's `snapshot` policy.

Reconnect tokens are known to the runtime alone and come out of it only with a new baseline. After a crash a session from before the last one can be resumed. A session admitted since is ended at the first tick, and its player enters again as the same character. One that reconnected since got a new token that no file has: its player waits until the old session's reconnect grace ends.

### What it does not do

The baselines are on the machine's own disk; losing it loses the world, as before. Diagnostics replay slices and `--replay` belong to the PostgreSQL hosts and do not read this history. The secret world seed (#1111) stays beside the save: a baseline carries it, and a bundle from before baselines still needs the file.

## Alternatives

- **A new baseline every second and no inputs.** Simpler, but it drops the history before knowing that the new state restores, and checking that each second would cost a zone restore each second.
- **Appending inputs to one open file.** Writes less, but needs a second format with its own rules for a cut-off end. A whole file each second is small because the history is short.
- **game-server's durable match pipeline with a file committer.** Takes a checkpoint with nearly every tick and replaces the graceful bundle these hosts already rely on.
- **A longer launcher limit alone.** The start would still grow with the world.

## Measured

Release zone host, world without players, process start until `/readyz` answers. Eight shared cores at a load of 9.6 to 14, so compare within the table, not with other machines.

| World age | Before | First start after the change (carry-over) | Every later start |
| --- | --- | --- | --- |
| 1 min | 4.3 s | 3.9 s | 2.2 to 2.6 s |
| 10 min | 18.3 s | 19.3 s | 2.5 s |
| 30 min | 48.6 s | 48.6 s | 2.4 s |

| Save size | Before | After |
| --- | --- | --- |
| Host running | 0 bytes: a crash lost the world | about 81 KB |
| World stopped, 1 / 10 / 30 min | 0.25 / 1.7 / 5.0 MB | about 0.17 MB at each age |

With 64 players who each send ten commands a second a file reaches about 270 KB just before the next baseline.

The tick was measured in process, 24,000 ticks per row and case (12,000 with 64 players), with the file writes and test restores on other threads:

| Players | p95 without | p95 with | Zone held to copy the history, longest | Zone held for a baseline, longest |
| --- | --- | --- | --- | --- |
| 1 | 0.89, 0.91 ms | 0.93, 0.86 ms | 0.17 ms | 0.34 ms |
| 64 | 4.3, 3.5 ms | 3.9, 4.1 ms | 1.5 ms | 1.2 ms |

The longest whole tick was 224 ms without storing and 133 ms with it: on this machine it is set by waiting for a CPU, not by either case. In an earlier round one hold with 64 players took 8.8 ms for the same reason.

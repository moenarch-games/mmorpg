# Isendale (zone 2)

A northern dale below the Crown, and a start with something to do: the village of Tarnwick, wolves
in the forest round it, a Redbrand toll camp on its track and nine quests from the green to the
camp's leader (#2118). Its ground is #2096's, its forest and light #2102's. All names are working
names, open to the owner (Atlas 5.1.i2118).

## Where it is written

Everything is data under `content/isendale/`, read by the same loaders as Greyhaven's and bound in
[isendale/population.rs](../crates/mmorpg-greyhaven/src/isendale/population.rs). `check-content`
checks it all, and `docs/TUNING.md` applies to it.

| File | Holds |
| --- | --- |
| `creatures/`, `loot/` | The enemies' numbers and loot, by family |
| `spawns/` | One file per named area: its creatures, people and quest props. A row must stand in its file's area |
| `sites/` | The built places ([site.rs](../crates/mmorpg-greyhaven/src/site.rs)): houses, closed buildings, props, trodden paths, clearings in the forest, and the people's days |
| `quests/the-first-hour.json` | The nine quests |
| `vendors/`, `practice-yard.json`, `waystones.json` | Trade, the yard's bounds and dummies, the stone |
| `discoveries.json` | Ore veins, caches, landmarks, the wolves' den and the rare ([discoveries.rs](../crates/mmorpg-greyhaven/src/discoveries.rs)) |
| `dressing/sites.json` | What clients draw the sites from, exported from `sites/`; a test keeps it current |

After a change to `sites/` or the practice yard, regenerate the drawing, and after a changed
clearing the forest too:

```sh
cargo run -p mmorpg-scenery --example export-site-dressing > content/isendale/dressing/sites.json
cargo run -p mmorpg-presentation --example export-cathedral-forest -- --zone isendale > content/isendale/dressing/cathedral-forest.json
```

A `site` and a `discoveries` file belong to no zone: another zone lists its own and gets the
collision, the drawing and the finds without new code.

## Places

- **Tarnwick**, on the bench above Isen Tarn, round a green that is the spawn pad and stays empty.
  North of it the reeve's farmhouse and Dagny's and Leif's cottages, west a third cottage, south
  the long hall, Signe's cottage and the smithy with its open forge. All but the smithy are
  walk-in. The market, the well and the waystone stand on the green's edges, the practice yard and
  the store east of it, the graveyard with Brother Osmund south-west.
- **The toll camp**, on the Tarnwick Track 580 m east: half a barricade across the track and a
  palisade round three tents.
- **The Shelf Den**, at the head of the West Shelf 730 m west, and Hoarback above it.
- **Below the Tor**, 470 m south-east: three ore veins, the digger's basket and crates, and the
  Tor Beacon on its rise.
- **Tarn Beck**, downstream of the tarn: the snagged net, the torn sack and the red rag.

## People

| ID | Name | Does |
| --- | --- | --- |
| 2001 | Reeve Asta Holm | Quests; walks the green twice a day |
| 2002 | Yardwarden Eirik Stone | Quests, at the practice yard |
| 2003 | Trader Signe Vik | Sells starting gear and smoked eel |
| 2004 | Smith Halvard Ness | Forges from iron ore and wolf pelts |
| 2005 | Brother Osmund | Spirit healer |
| 2006 | Fisher Dagny | Quest |
| 2007 | Woodcutter Leif | Quest |
| 2008, 2010 | Goodwife Runa, Old Ivar | Residents |
| 2009 | Watchman Sten | Guard on the track |

Seven of them sleep in a house and run errands by day; Eirik, Osmund and Sten keep their posts.

## Enemies

| ID | Name | Level | Where |
| --- | --- | --- | --- |
| 221 | Store Rat | 1 | Behind the yard; fights only when struck |
| 201 | Tarn Wolf | 1–2 | The forest edge round the bench (1), the tarn, the pines and the track (2) |
| 202 | Fell Wolf | 2–3 | Below the Tor, the way to the shelf, the den |
| 203 | Hoarback | 4 elite | Above the den; the zone's rare |
| 211 | Redbrand Reaver | 3–4 | The toll camp |
| 212 | Redbrand Boltman | 3–4 | The toll camp |
| 213 | Redbrand Tollkeeper | 4 | The bar on the track |
| 214 | Skarde Ironhand | 5 elite | The back of the camp, behind a shield |

They use the figures, attacks, leash, respawn and loot rules the game has. The raiders are
Redbrands because those are the only raiders with figures.

## The first hour

| ID | Quest | From → to | Asks |
| --- | --- | --- | --- |
| 2001 | A Word with the Yardwarden | Asta → Eirik | Speak with him |
| 2002 | Rats in the Store | Eirik | 3 Store Rats; its text teaches the controls |
| 2003 | Wolves at the Forest Edge | Eirik → Asta | 4 Tarn Wolves |
| 2004 | Grips for the Smith | Asta | 3 Wolf Pelts, speak with Halvard |
| 2005 | What the Beck Carries | Dagny | Look at three things down the beck |
| 2006 | Ore from the Tor | Asta | Carry the ore basket to Halvard |
| 2007 | The Den on the Shelf | Leif | Find the West Shelf, 4 Fell Wolves |
| 2008 | The Bar on the Track | Eirik | 4 Reavers, 2 Boltmen, the Tollkeeper |
| 2009 | Skarde Ironhand | Eirik → Asta | Skarde |

2004, 2005 and 2007 open together after the wolves; 2006 follows 2004, 2008 follows 2005 and 2009
ends the chain. A character carries these quests through every zone, as it carries Greyhaven's
here.

IDs count from 2001 for people, quests, caches, the rare, evidence and the load; from 201 for
creature templates; from 20 001 for spawns; and sites' colliders are 50 000–59 999.

## Run it

```sh
MMORPG_ZONE_IDS=2 cargo run --release -p mmorpg-game-server --bin mmorpg-zone-host
cargo run --release -p mmorpg-client -- --zone 2 \
  --url https://127.0.0.1:4433/game/matches/zone-2 --certificate target/dev-tls/cert.pem
```

The host also takes its certificate from `MMORPG_CERT_PEM` and `MMORPG_KEY_PEM`
([NATIVE_CLIENT.md](NATIVE_CLIENT.md)).
`scenarios/bots/isendale-first-hour.toml` plays the first quests headlessly
([SCENARIOS.md](SCENARIOS.md)); `docs/reviews/isendale-first-hour/` shows the places.

## Not here yet

No herbs: the game has neither an herb item nor its art. Dummies teach nothing by themselves;
Greyhaven's lessons are bound to its steward. No food restores health, so the trader sells none
that does.

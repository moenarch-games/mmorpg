# Greyhaven content coherence (#1644)

Step 1 of campaign #1568: a read-only inventory of Greyhaven's content and of how its domains
relate, built on the loaders the game already runs. [greyhaven.md](greyhaven.md) is the generated
report; this page says how to regenerate and read it, and what a reading of it found.

```sh
cargo run -p mmorpg-core --example content-coherence -- --out docs/reviews/coherence/greyhaven.md
```

The example (`crates/mmorpg-core/examples/content-coherence.rs`) reads the zone's validated
content (`greyhaven_vale::content()`, the value every host binds), the Redbrand Depths' content,
the item catalog and finds, the settlements' structure tables, the village props and the
presentation's chore table, and relates them by ID. It owns no data, writes nothing back and adds
no runtime path; rerun it after a content change and review the diff. The report names the content
revision it was generated from.

## How to read it

- **Proven contradictions** are things the content says that cannot hold for a player: a quest
  step whose creature never spawns, an item a step consumes that nothing grants, a vendor outside
  any settlement, a chore row naming no NPC or the wrong number of errands, a person, routine point
  or spawn inside a solid structure.
- **Design warnings** are questions the content cannot settle on its own because the intent is not
  authored: reward and loot outliers against the median, orphan items, wide level spreads with no
  band to compare against, fight steps far from their giver, residents with no chores.
- **Already enforced** lists what the loaders refuse, so the report does not repeat those checks.

Outlier thresholds (3× the median, 500 m, a 3-level spread) are a reading aid, not a budget.

## What the reading found (content revision `8d6dad6e0456a874`)

**No proven contradiction.** The loaders already refuse every dangling name, spawn outside its
area, stranded departure and missing loot table, and the extra cross-domain checks (spawnable
targets, consumed items, vendor placement, chores, solid structures) found none either. Two
apparent orphans on the first run were sources the report had missed and now counts: boar
skinning (`skin_yield`) and the Depths boss chest.

**Documentation drift (hand-checked against the generated level bands).** `docs/GREYHAVEN_REGION.md`
says Fenwater Crossing holds "field marauders (3), boars"; its spawns are Field Marauders and River
Crayfish, no boars. It also omits creatures that do stand: the Southwood Stags, Westmere Woods'
Brown Bears, the Crown Foothills' Highland Rams and Redbrand Bandits and Crossbowmen (level 5), and
the Marsh-Lake Wetlands' Bog Toads. Not fixed here (no content or doc changes in this step).

**Design warnings worth the owner's eye** (full list in the report):

- Level spreads with no band to judge them: Southmeadow Downs (Grain Rats 1 beside a Hill Ogre 5),
  Crown Foothills (Timber Wolves 2 beside level 5 Redbrands and an ogre), Southwood, Millbrook Farm.
- *Ogres of the Heights* (28) sends players 827 m from Watchman Garth to the nearest Hill Ogre.
- *Return to Greyhaven* (9) pays over 3× the median copper-equivalent per XP (100 copper and a
  25-copper choice for 300 XP).
- The Roadside Raider (level 3, always standing at Millbrook) and the Redbrand Horn Scout drop
  nothing at all, while the elites (Garrick, Old Scarback, the Shrine Warden, Ironback, the Deserter) drop 3–9× the median per level.
- Seven routine residents, Innkeeper Hob Ferris and Trader Maren among them, have no chores row and
  hold nothing all day.

## Fenford after the pilot (#1655, content revision `e5cb8219dc74fcd6`)

Fenford is the first settlement authored by relation (`content/greyhaven/settlements/fenford.json`
over `content/greyhaven/archetypes.json`, Atlas 5.1.i1655 and 5.3.i1655). The regenerated report
shows:

- **Named places** with stable IDs (`ford-inn`, `wynne-mill`, `mill-cottage`, `osk-cottage`,
  `ilsa-cottage`, `fenford-well`, `maren-stall`, `ilsa-netting-place`, `osk-ford-post`), and for
  each person the place it works at and lives in, which loading checks instead of the report
  inferring them from distance. Osk's 100 m walk home is stated (`lives_away`).
- **Maren's stall, Ilsa's drying nets and Osk's ford post** (a lantern post, his boat drawn up on
  the bank) now stand. Maren sells the Fenwater's goods (smoked eel, crayfish tails, netting twine),
  and her markup, rates and work chore each name their layer: settlement default, archetype or her
  own.
- **River goods:** River Crayfish drop tails and claws beside their coin, about 5.4
  copper-equivalent a kill, under the median per level.
- ***Tusks and Tallow*** now has its boars 104 m from Hob, on the crossing's south meadows at level 2
  (see Atlas 5.1.i1655-2 for why not the crossing's 3–4).
- **Chores:** every Fenford resident holds something; the routine warning lists five residents
  elsewhere, down from seven.
- **No new contradiction or warning.** The documentation drift on the crossing's boars is resolved;
  the other drift above stands.

## Fenford before the pilot (content revision `8d6dad6e0456a874`)

The report's Fenford section resolved the five people to their posts, homes, errands, quests,
stock, nearby creatures and props. What it showed for a migration to fix or author:

- **Buildings exist only as unnamed boxes.** Fenford's ten structures (three walk-in cottages, the
  walk-in farmhouse that is the Ford Inn, the windmill, well, waystone, two crates and a cart) carry
  no name or ID beyond their collider; "the Ford Inn" is a code comment and the inn's identity is
  its props (inn sign, bar counter, candles). Every NPC-to-building link in the report is inferred
  from distance.
- **Homes:** Hob sleeps in the inn; Miller Wynne and Trader Maren share the cottage at [100200, 22400] (he
  at its hearth); Ferryman Osk lives in the cottage at [100200, 19200], about 100 m from his post; Netter
  Ilsa in the cottage at [103600, 19000].
- **Ferryman Osk's post has nothing to mark it.** He stands at the ford in Fenwater Crossing, 32 m
  from the nearest structure (a crate), with no ferry, rope post, boat or prop near him, though his
  quests are about the rope and the stakes.
- **Trader Maren's documented stall does not exist.** `residents.rs` and `GREYHAVEN_REGION.md` say
  she keeps a stall by the square; she stands 16 m from the well with no structure or prop within
  10 m. Her stock is the Outpost's padded gear plus three level 6 rewards (mace, jerkin, cowl) that
  are also rewards of *Deeper into the Hollow*, *The Delving Workings* and *The Guardian Below*; nothing she sells or buys
  relates to the river or the village's trades (decision 8, origin-driven availability).
- **The river yields nothing of the river.** River Crayfish, the only always-standing creature in
  Fenford proper, drop 2–6 copper and no item; Netter Ilsa (nets) and the ferry have no fish, net or
  river goods anywhere in the catalog.
- **Hob's *Tusks and Tallow* (18)** asks for Young Boar tusks; the nearest boar stands 306 m away in
  King's Road Downs, consistent with the data but not with the doc's boars at the crossing.
- **Miller Wynne's** only quest, *The Missing Mill Wheel* (74), builds the brake wheel at his
  windmill; his day holds a sack on a noon errand to the well and nothing at work.
- **Nearby threats** are Field Marauders (3) on the crossing's meadows, River Crayfish (3–4) on the
  bank, and three level 4 Redbrand Bandits that stand only during Carter Aldo's crossing.

## Gaps for the #1568 schema slice

Listed with their evidence in the report's *Gaps* section: buildings without identity, routines
authored as Rust coordinates, no authored level bands, quest levels or item power budgets, quest
NPCs split between area files and Rust modules, NPC names as cross-domain string keys (figures,
chores), code-owned creature bindings and encounter lists outside `check-content`, no origin,
culture or faction field, and no settlement entity.

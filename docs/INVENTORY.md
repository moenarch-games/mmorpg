# Starter inventory rules

The core inventory value introduced by #82 owns catalog validation and atomic
bag operations. It has exactly 16 ordered slots, indexed 0–15. Empty slots are
`None`; occupied slots contain a catalog item and a nonzero `u16` quantity at
or below that item's stack limit. `ItemStack::new` validates imported stacks;
private fields and a fixed-length slot array prevent unchecked or truncated
imports. Queries expose immutable slots.

The catalog is content (#1595): [`content/greyhaven/items/`](../content/greyhaven/items/), one
file per item category (`weapons`, `armour`, `pelts`, `ore`, `provisions`, `trophies`,
`quest`), each item defined once by name with its stable `id`, `stack` limit (1 when omitted),
equipment `slot` or melee `weapon` family (which implies the main hand), `stats` and `value` in
copper. A weapon may also name the fight weapon it is under the fresh fighting rules (`fight`, a
file of [`content/fight/weapons/`](../content/fight/README.md#which-weapon-a-fighter-holds)) and be
a `pair`, one item that is a weapon in each hand and takes both hands; an off-hand item may be a
`shield` (#1908, Atlas 5.2.i1908). Under those rules the equipped items alone say what a fighter
holds. All current weapons have moves. The earlier rules read only the `weapon`
family. `starter` lists the classes whose new characters start with the item equipped (#1884):
the Warden a Worn Shortsword and Worn Buckler, the Ranger a Worn Shortbow, the Rogue a pair of
Worn Daggers, the Arcanist and the Necromancer a Worn Wand, the Druid a Worn Staff, the Cleric a
Worn Mace; each class's starter weapon names a fight weapon. It is compiled in and loaded once (`greyhaven_vale::items`) and handed to core in Greyhaven's
ruleset (`ruleset.rs`, `item_catalog()`, #1633):
`ItemTemplate::check` (`inventory.rs`) holds the generic rules (gear stacks to one, stats only on
gear, a weapon family only in the main hand), and loading checks that each file's items fit its
category, names and IDs are unique, only quest items are worth nothing, the IDs code names
(quest items, gathering materials, the starter grant and the great weapons) still name the same
items, and computes `max_equipped_stamina()` (the heaviest piece of every slot, 15 today) from
the loaded catalog.

The immutable catalog revision is 3 (revision 1 held only items 1 and 2, and
revision 2 items 1–9, with the same names and limits; revision 3 adds the Wolf
Pelt quest item):

| Stable item ID | Name | Stack limit | Equipment slot | Sta | Str | Agi | Int |
| ---: | --- | ---: | --- | ---: | ---: | ---: | ---: |
| 1 | Torn Fur | 20 | — | | | | |
| 2 | Worn Dagger | 1 | main hand | 0 | 2 | 2 | 0 |
| 3 | Militia Shortsword | 1 | main hand | 1 | 3 | 0 | 0 |
| 4 | Apprentice Wand | 1 | main hand | 0 | 0 | 0 | 4 |
| 5 | Pine Buckler | 1 | off hand | 2 | 0 | 0 | 0 |
| 6 | Cloth Hood | 1 | head | 1 | 0 | 0 | 2 |
| 7 | Padded Tunic | 1 | chest | 2 | 0 | 0 | 0 |
| 8 | Padded Trousers | 1 | legs | 1 | 0 | 0 | 0 |
| 9 | Worn Boots | 1 | feet | 1 | 0 | 2 | 0 |
| 10 | Wolf Pelt | 10 | — | | | | |

Zero and unknown IDs fail closed. IDs are never reassigned. Names, limits,
slots and stats are content, not client preferences. Equippable items stack to
one; prices are per-vendor content ([Vendors](#vendors-67)).

Insertion fills matching stacks in ascending slot order, then empty slots in
ascending order. The entire requested quantity must fit. Moves to an empty
slot split or transfer a stack; moves to the same item merge exactly the
requested quantity, never silently clamp it. Moving a complete stack onto a
different item swaps the slots; partial swaps fail. A valid move to the same
slot is a no-op. Invalid slots, empty sources, zero/excess quantities and
insufficient capacity leave every original slot unchanged.

Public API tests exercise the stack boundaries, deterministic fill order,
full bags, atomic overflow, split/merge/swap behavior and a bounded matrix of
2,601 moves that checks item conservation and unchanged refusals independently.
There is no randomness, persistence I/O, wall clock or heap allocation in
these operations.

## Authority and recovery (#83)

Each admitted player starts with three Torn Fur in slot 0 and one Worn Dagger
in slot 1. The grant is deterministic core content; no client grant command
exists. A fresh admission gets a fresh bag. Reconnect within the session grace
preserves its bag; durable character saves remain #30/#40.

`MoveItem` uses the existing bounded sequenced intent queue. It resolves against
the sender's own bag at tick step 1. Dead players cannot move items. Invalid
moves and exhausted revisions report `InvalidInventoryMove`; an overfull target
reports `InventoryFull`. Refusals and validated same-slot no-ops leave bag revision
unchanged. A changed bag increments its nonzero `u64` revision. Overflow refuses the entire
move. Death, release and reconnect never grant or remove items.

Canonical snapshots preserve ordered slots, revision and pending moves.
Recovery rejects invalid catalog stacks or a zero revision. Catalog revision, item names/limits, starter grant and declared RNG
seed enter content identity. Greyhaven content revision 4 deliberately preserves
the revision-3 RNG seed, preventing an economy-only change from rerolling combat.
Older snapshots/recovery bundles require explicit migration or fresh state.

Core projects the complete bag every tick; the protocol sends the bag sheet
(revision, bag, equipment and stat totals) only until the client acknowledges it
(#544), and a client keeps its copy meanwhile. A dropped change is sent again
until acknowledged. Projection queries never mutate authority; see
[PROTOCOL.md](PROTOCOL.md).

Core recovery/loss fixtures, the `inventory-resume` real-session scenario, a real
native WebTransport move/resume/merge test, and the browser WASM adapter prove
ownership, sequenced moves and sheets sent until acknowledged (#544). Browser bags presentation (#84) reads these sheets; loot and money are in [LOOT.md](LOOT.md), equipment and vendors below.

## Equipment

A player has six equipment slots, each empty or holding one catalog item made
for it: 0 main hand, 1 off hand, 2 head, 3 chest, 4 legs, 5 feet (wire and
canonical index). There are no rings or level requirements. A weapon that takes
both hands, a two-handed great weapon (#1073) or a pair (#1908, the Worn Daggers
and the Worn Hand Axes), leaves the off hand empty: equipping one sends the
off-hand item to the bag, and equipping an off-hand item sends that weapon there.
`Equipment` validates imported slots, so an unknown item, an item in the wrong
slot or an off-hand item beside such a weapon cannot be restored.

Each item adds `u8` stamina, strength, agility and intellect; a player's totals
are the sums over its equipped items, with no base attributes.

- Maximum health is `player_max_health(level) + 5 × stamina`. Every rule that
  reads a player's maximum (regeneration, release, heal over time, level-up
  growth, projection, entity health percent and recovery bounds) uses it.
- The class damage bonus is half the primary stat, rounded down: strength for
  Wardens and players without a class, agility for Rangers, intellect for
  Arcanists. It is added to both ends of the player melee range (auto-attack
  and the weapon roll of weapon strikes and Cleave), to each direct spell hit
  (Firebolt, Frost Nova and the like), to every Blizzard, beam and Drain Life
  pulse and to a damage-over-time opener's up-front hit (#884). The ticks of
  damage and healing over time, shields, mana and other resources ignore gear.

`EquipItem { bag_slot }` and `UnequipItem { equipment_slot }` are sequenced
intents resolved in tick step 1 like `MoveItem`:

- Equipping needs an existing, occupied bag slot (else `InvalidInventoryMove`)
  whose item has an equipment slot (else `NotEquippable`). The item leaves the
  bag, and an item already in that equipment slot takes its place in the same
  bag slot, so a full bag never blocks equipping.
- Unequipping needs an existing, occupied equipment slot (else
  `InvalidInventoryMove`) and moves the item to the lowest empty bag slot
  (none: `InventoryFull`).
- Dead players are refused with `YouAreDead`; equipping in combat or while
  casting is allowed.
- Every refusal and revision exhaustion leaves bag, equipment, health and
  revision unchanged. A success increments the bag's revision: bag and equipment share one revision
  and one sheet.
- Current health keeps its fraction of the maximum: `health × new / old`, rounded
  down and at least 1 (#1950, Atlas 5.3.i1950). Full stays full, and taking gear
  off and on again never heals; it may lose a point to rounding. A level-up is
  not an equipment change: it adds the growth and keeps the missing health
  ([PROGRESSION.md](PROGRESSION.md)).

Canonical player records hold the six item IDs after the bag; the self sheet
carries the bag, the equipment and the four stat totals (84 bytes), and every
projection carries the viewer's melee damage range (see
[PROTOCOL.md](PROTOCOL.md)). Starter admission equips nothing; the gear drops
from humanoids ([LOOT.md](LOOT.md)). The browser decodes the equipment and its
stats with the bag and keeps them under the same revision rules; the character
pane below shows them.


## Vendors (#67)

Each vendor has its own stock and its own prices (#1558, owner decision Atlas 5.3.i1558). The
economy is data, compiled into every build (no file I/O at run time):

- [`content/greyhaven/items/`](../content/greyhaven/items/): each catalog item's **value** in
  copper beside its definition, and its **category** (weapon, armour, pelt, ore, provisions,
  trophy, quest), which is the file it is defined in; quest items have no value.
- [`content/greyhaven/vendors/`](../content/greyhaven/vendors/), one file per vendor NPC, named
  by the NPC's name: a **markup** over value (percent) for each offer without its own `price`,
  the offers in wire order (a recipe adds `materials`, #917) and **buys**, a buy-back rate per
  category (percent of value) plus `default`.

A vendor pays `floor(value × rate / 100)` per unit, at least 1 copper where it buys the
category; a category at rate 0 or absent (with no `default`) is refused with `NotSellable`, as
are quest items at every vendor. Most offers are unlimited; a few are limited (below).
`greyhaven_vale::economy` resolves the
names and checks what spans files: each vendor NPC named
exactly once, Bram, Maren and the smith bound, and no vendor buying an item back for as much
as any vendor sells it. `VendorStock::new` and `BuyRates::new` (`vendor.rs`) validate each
stock and its rates (at most 100%, never quest items). `ZoneContent::with_vendors` binds stocks
to NPCs with the `Vendor` role and enters every item value, every vendor's rates and every
offer into content identity without changing the AI/combat seed.

| Vendor | Markup | Buys back (percent of value) |
| --- | ---: | --- |
| Innkeeper Bram Tolliver (NPC 3) | 100% | provisions 50, pelt 25, weapon 15, armour 15, anything else 20 |
| Trader Maren (NPC 42, Fenford) | 125% | trophy 30, anything else 25 |
| Smith Wulfric Hale (NPC 43) | 100% | ore 50, weapon 40, armour 30, pelt 10; refuses provisions and trophies |

What each vendor charges, before and after #1558 (Bram's dagger keeps a price under its value
of 8 so a new character's sold starter bag still affords it):

| Vendor | Item | Old | New |
| --- | --- | ---: | ---: |
| Bram | Worn Dagger | 5 | 4 |
| Bram | Worn Boots, Padded Trousers | 12 | 12 |
| Bram | Padded Tunic, Cloth Hood | 15 | 15 |
| Bram | Pine Buckler | 20 | 20 |
| Bram | Militia Shortsword, Apprentice Wand, Militia Spear | 25 | 25 |
| Maren | Worn Boots, Padded Trousers | 12 | 15 |
| Maren | Padded Tunic | 15 | 19 |
| Maren | Pine Buckler | 20 | 25 |
| Maren | Militia Shortsword, Militia Spear | 25 | 32 |
| Maren | Brute-Breaker Mace, Greyfang Scout Jerkin, Hollow-Delver's Cowl | 45 | 45 |
| Smith | Hollowpine Boar-Spear (+ 4 ore, 2 hides, 2 tusks) | 20 | 20 |
| Smith | the four great weapons | 60 | 60 |

Since #1655 Maren keeps a stall of the Fenwater's goods instead of the gear above: Smoked Eel 5,
Crayfish Tail 3 and Netting Twine 4 copper, at Fenford's markup of 125 from its settlement file
(`content/greyhaven/settlements/fenford.json`), which also sets her rates below and her 40% for
provisions.

What each vendor pays per unit (old: every vendor paid the same; — refuses):

| Item (category, value) | Old | Bram | Maren | Smith |
| --- | ---: | ---: | ---: | ---: |
| Torn Fur, Wolf Pelt, Lurker Scale (pelt, 4) | 1 | 1 | 1 | 1 |
| Boar Hide (pelt, 8) | 2 | 2 | 2 | 1 |
| Iron Ore (ore, 8) | 2 | 1 | 2 | 4 |
| Stolen Grain Sack, Supply Sack (provisions, 4) | 1 | 2 | 1 | — |
| Boar Tusk, Sunken Relic, Redbrand Orders (trophy, 4) | 1 | 1 | 1 | — |
| Worn Dagger (weapon, 8) | 2 | 1 | 2 | 3 |
| Militia Shortsword, Apprentice Wand, Militia Spear (weapon, 25) | 6 | 3 | 6 | 10 |
| Fine/Balanced Militia Shortsword, Long-hafted Militia Spear (weapon, 32) | 8 | 4 | 8 | 12 |
| Brute-Breaker Mace (weapon, 36) | 9 | 5 | 9 | 14 |
| Hollowpine Boar-Spear (weapon, 40) | 10 | 6 | 10 | 16 |
| Garrick's Cleaver (weapon, 56) | 14 | 8 | 14 | 22 |
| the four great weapons (weapon, 60) | 15 | 9 | 15 | 24 |
| Thornreaver Blade (weapon, 72) | 18 | 10 | 18 | 28 |
| Worn Boots, Padded Trousers (armour, 12) | 3 | 1 | 3 | 3 |
| Cloth Hood, Padded Tunic (armour, 15) | 4 | 2 | 3 | 4 |
| Pine Buckler (armour, 20) | 5 | 3 | 5 | 6 |
| Greyfang Scout Jerkin, Hollow-Delver's Cowl (armour, 36) | 9 | 5 | 9 | 10 |
| Ironback Hide Jerkin, Deserter's Faded Cowl (armour, 48) | 12 | 7 | 12 | 14 |
| Captain's Scarred Brigandine, Redbrand Command Signet, Marshal's Commendation Greaves (armour, 72) | 18 | 10 | 18 | 21 |
| Quest supplies and lent trial arms (quest) | 0 | — | — | — |

`BuyItem { npc, offer, quantity }` and `SellItem { npc, bag_slot, quantity }` are
sequenced intents resolved in tick step 1 like `MoveItem`:

- dead players are refused with `YouAreDead`; an NPC without bound stock (or a
  missing offer) with `InvalidVendor`; a player whose horizontal distance to the
  vendor's feet exceeds 5 m (500 units, inclusive) with `OutOfRange`;
- a purchase costs `price × quantity` (computed without overflow): too little
  copper is `NotEnoughMoney`, a bag that cannot take the whole quantity is
  `InventoryFull`, quantity zero is `InvalidInventoryMove`;
- a sale removes `quantity` units from one bag slot and pays this vendor's price for them;
  an item this vendor does not buy is `NotSellable`;
  an invalid or empty slot, zero or excess quantity is `InvalidInventoryMove`,
  a balance that would overflow `u32` is `MoneyOverflow`;
- each refusal targets the vendor NPC and leaves bag, copper and revision
  unchanged; an exhausted bag revision is `InvalidInventoryMove`;
- a trade commits bag and copper together and increments the shared bag
  revision, so the next projection carries the complete sheet and copper.

Pending trades are canonical intents and continue exactly after recovery; the
`vendor-resume` scenario covers reach, copper, refusals and a connection resume.

### Stock limits (#1589)

An offer is unlimited unless its vendor file gives it a `limit` (owner decision Atlas
5.3.i1589): `{"per_player": N, "refill_minutes": M}` lets each character buy N per period,
`{"global": N, "refill_minutes": M}` holds N for everyone in the zone. The loader allows one
scope, 1–999 units and a period of 1 minute to a week (`VendorStock::new` refuses the rest
with `InvalidLimit`), at most 32 limited offers per zone, and the limit enters the content
revision.

| Vendor | Offers | Limit |
| --- | --- | --- |
| Trader Maren | Smoked Eel (#1655) | 5 per character per hour |
| Smith Wulfric Hale | the four great weapons | 2 each per half hour, for everyone |

Periods are fixed windows of the zone clock (`tick / refill_ticks`): every limited offer
refills at the same boundaries for everyone, and refill is computed when a count is read, so
there is no per-tick work. The zone remembers, as canonical state, how many units of each
limited offer were sold this period (globally, or per buyer: the durable character, or the
session of a player without one). A purchase checks the count before settling and counts the
units in the same step that commits bag and copper; a buy beyond what is left is refused whole
with `SoldOut` (global) or `PurchaseLimit` (per player), leaving bag, copper and the count
unchanged. Counting a sale drops every count an earlier period left.

A character's count survives logout and reconnect within the period in that zone. It is zone
state, not part of the character record (ADR 0023: hot state stays in memory): a crash rolls
the counts back to the last snapshot, so at worst one more unit sells, a world upgrade onto
changed content starts every offer full, and a count does not follow the character to another
zone. Each viewer's records sheet (the waystone sheet, [PROTOCOL.md](PROTOCOL.md)) carries the
limited offers it or everyone bought from this period, with the tick they refill; it is
rebuilt only when a limited sale changes the counts.

Both clients show a line under each limited offer from `items::offer_limit_text` (`Limit 1 per
hour`, `Limit reached · more in 42 min`, `1 of 2 in stock · restocks in 12 min`, `Sold out ·
restocks in 12 min`) and disable **Buy** while it is spent; the browser reads the lines through
`vendorOfferLimits(npc, tick, views)` when the vendor, its views or the minute change.

### Browser vendor window

Open **Vendor** or press V. The window names the nearest projected vendor NPC
and lists its offers (name, price, stats) with **Buy**, and every occupied bag
slot with what this vendor pays for the whole stack (or "not bought here", with **Sell**
disabled) and **Sell** (the whole stack; `vendorSales(npc, slots)`, read once per bag sheet and
vendor; the native window shows the same `items::sale` rows). Buttons are
enabled only within 5 m of the vendor (measured in XZ from projected positions,
as the zone does), with enough copper for an offer, while alive and with a
current bag sheet, and one trade waits for its answer before the next. Copper
and items change only with the zone's next sheet; refusals addressed to the
vendor appear in the window. Escape or **Close** closes it; opening it closes
Bags, Loot and the character pane, and Escape from the world closes Loot, then
the vendor, then the character pane, then Bags.

## Browser Bags panel (#84)

Open **Bags** or press B from the world canvas. All 16 slots show core catalog
names and received quantities. Select an occupied slot, enter a whole-number
quantity (default: the full stack), then select a destination. Selecting the same
slot cancels. This supports split, transfer, merge and full-stack swap using the
shared command path; the core decides whether each move is allowed. The slots
stay unchanged while an intent is pending, and server refusals appear in the
panel. Escape or **Close** closes it without leaving the world.

Missing sheets retain the prior bag. A projection always carries the held bag sheet's revision, so a newer revision
never arrives without its bag (#544).
Stale ticks/revisions and another viewer/zone/content identity cannot replace the
cache. Entry binds the current source identity and leave/reset removes prior
slots, selection and feedback. A fresh entry still gets a fresh starter bag;
character/world persistence belongs to #30/#40.

## Browser Character pane (#129)

Open **Character** or press C from the world canvas. The pane lists the six
equipment slots in wire order (main hand, off hand, head, chest, legs, feet)
with catalog names and stats (for example `+2 Strength, +2 Agility`), empty
slots as Empty, then the Stamina, Strength, Agility and Intellect totals of the
self sheet and the viewer's projected Health `current / max` and Damage
`min–max`. In Bags, selecting a stack whose catalog item has an equipment slot
offers **Equip** (`EquipItem { bag_slot }`); an occupied pane slot offers
**Unequip** (`UnequipItem { equipment_slot }`). Bag slot tooltips show item stats.

The pane reads the Bags panel's received cache: bag and equipment share one
revision, so the same retain/pause rules apply, and slots, totals, health and
damage stay unchanged while an intent is pending. The client never predicts a
swap or a health change. `NotEquippable`, `InventoryFull` on unequip, dead
players and the existing inventory refusals appear as readable feedback in both
panels. Escape or **Close** closes the pane. Escape inside an open panel closes that
panel; from the world it closes Loot first, then the vendor, then the pane, then
Bags. Opening Loot or the vendor closes Bags and the pane. While an equip or unequip awaits the zone's
answer, Equip and Unequip are disabled, so a double click cannot send a second
change that would only be refused.

The catalog JSON carries an ordered `items` array of `{id, name, maxStack, slot,
stats, find, detail}` from core (`slot` is `null` or the camel-case slot name). The browser decodes it
strictly and uses its names, without reproducing grant or bag-mutation rules.
Focused state tests and real Chromium cover commands, refusal, fresh-session
reset, keyboard close and narrow/short viewport layouts.

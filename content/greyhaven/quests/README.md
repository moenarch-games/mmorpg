# Greyhaven quests

One file per area or storyline (`<chain>.json`): its quests, keyed by name, and the evidence spots,
load sources, attitudes and confrontations they use. `mmorpg-core` compiles the files in and loads
them once (`crates/mmorpg-core/src/content/greyhaven_vale/quests.rs`, #1607); the zone validates
the result when it binds it. The files are part of the [tuning loop](../../../docs/TUNING.md):
the editor checks them against `content/schemas/quests.schema.json`, `check-content` runs the
loader over them, and `bun run dev` reloads the local zone on an edit. A new file is also listed
in the loader's `FILES`.

```json
"Cut Sacks, Red Rags": {
  "id": 33,
  "giver": "Tanner Hilda Brook",
  "ender": "Tanner Hilda Brook",
  "prerequisite": "The Wolfrun Cart",
  "text": "The pack never found my cart by chance. …",
  "objectives": [
    {"inspect": {"spot": "the cut sacks"}},
    {"inspect": {"spot": "the bait rack"}}
  ],
  "rewards": {"experience": 200, "copper": 10, "choices": ["Padded Tunic", "Militia Spear"]}
}
```

- `id`: the stable wire and save identity. IDs are unique across all files; never renumber one.
- Everything else refers by name, and loading refuses a name that does not resolve:
  - NPCs (`giver`, `ender`, `npc`, `to`, `departs`, attitude and confrontation keys): the name in
    `spawns/` or a quest NPC module, which must be unique.
  - Creatures (`creature`, `from`): the template's name in `creatures/`.
  - Items (`item`, `choices`, `hands`, `shown`, `supplies`): the name in `items/`.
  - Areas (`area`): the name in `areas.json`.
  - Quests (`prerequisite`, `requires`, `recommendation`): the quest's key in any file.
  - Evidence spots (`spot`) and load sources (`load`): their key in any file's `evidence` or
    `loads`; each also has a stable `id`.
  - Structure pieces (`piece`) and mechanism sequences (`sequence`): their names in the Greyhaven
    modules that build them.
- `objectives`: up to the quest sheet's limit, each one generic kind (`kill`, `collect`, `talk`,
  `explore`, `inspect`, `deliver_load`, `build`, `decide`, …; the schema lists them all). Behaviour
  no generic kind covers is a named hook, `{"hook": "apprenticeship.cleave"}`; the code defines the
  hooks and loading refuses any other name.
- `supplies`: items the giver hands over on accepting, optionally only to some `classes`.
- A consumed `use_item` that triggers a confrontation can be retried at its NPC while a later
  kill or collect objective still needs that foe; the evidence is not consumed a second time.
- `decision`: a decide objective's options, a plain label or `{label, copper, reward, hands,
  fight, departs}`. `departs` names the NPC who leaves the character's world after it turns the
  quest in with that option.
- `rewards`: `experience`, `copper` and the item `choices` (none when omitted).
- `note`: free text for authors, on the file or on a quest.

Code names a few quests, NPCs, evidence spots and load sources by ID where a rule needs one (the
Depths' qualifying quest, the apprenticeship's drills, the lures' stakes, the constructions'
timber); loading checks each still has the name it expects (`QUEST_HANDLES`, `NPC_HANDLES`,
`SPOT_HANDLES`, `LOAD_HANDLES`), so rename one only together with its handle.

### Recoverability

Use unsellable quest-catalog items for supplies. A quest-only consumable in a
`use_item` or `lay` objective must name its supply in the same quest. An active
quest's original giver can replace a missing loan or a still-needed supply;
completed consumption does not request another item. Replacements neither
reset progress nor duplicate held items.

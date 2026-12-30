/** A catalog export shaped like the WASM `catalog()` output, for decoder and UI tests. */
export function catalogJson(revision = "3"): Record<string, unknown> {
  return {
    format: "mmorpg.catalog",
    items: [
      { id: 1, name: "Torn Fur", slot: null, find: null, detail: "" },
      { id: 2, name: "Worn Dagger", slot: "mainHand", find: null, detail: "+2 Strength, +2 Agility" },
      { id: 9, name: "Worn Boots", slot: "feet", find: null, detail: "+1 Stamina, +2 Agility" },
      { id: 10, name: "Wolf Pelt", slot: null, find: null, detail: "" },
    ],
    contentRevision: revision,
    creatureTemplates: [
      { id: 1, name: "Timber Wolf", family: "wolf" },
      { id: 2, name: "Young Boar", family: "boar" },
    ],
    npcs: [
      { id: 1, name: "Marshal Elden Greywatch", role: "quest_giver" },
      { id: 2, name: "Tanner Hilda Brook", role: "quest_giver" },
      { id: 3, name: "Innkeeper Bram Tolliver", role: "vendor" },
      { id: 5, name: "Brother Aldous", role: "spirit_healer" },
      { id: 6, name: "Greyhaven Guard", role: "guard" },
    ],
    areas: [{ id: 1, name: "Greyhaven Outpost" }],
    classes: [
      { id: 0, name: "warden", resource: "rage" },
      { id: 1, name: "ranger", resource: "focus" },
      { id: 2, name: "arcanist", resource: "mana" },
    ],
    vendors: [{ npc: 3, offers: [{ item: 2, price: 9, text: "Worn Dagger · 9 copper (+2 Strength, +2 Agility)" }] }],
    equipmentSlots: ["Main hand", "Off hand", "Head", "Chest", "Legs", "Feet"],
    attributeNames: ["Stamina", "Strength", "Agility", "Intellect"],
    quests: [
      {
        id: 1, name: "Trouble in the Woods", text: "Slay six wolves.", giver: 1, ender: 1,
        experience: 150, copper: 10, choices: [],
      },
      {
        id: 2, name: "Pelts for the Tanner", text: "Bring me five wolf pelts.", giver: 2, ender: 2,
        experience: 200, copper: 15, choices: [9, 2],
      },
      {
        id: 3, name: "The Missing Farmhand", text: "Ask at the outpost.", giver: 2, ender: 1,
        experience: 100, copper: 5, choices: [],
      },
    ],
    abilities: [
      { id: 1, name: "Heroic Strike", user: "warden", level: 1, cost: 15, castTicks: 0, channel: false, cooldown: 0, rangeLabel: "Melee range" },
      { id: 2, name: "Shield Bash", user: "warden", level: 2, cost: 10, castTicks: 0, channel: false, cooldown: 360, rangeLabel: "Melee range" },
      { id: 9, name: "Firebolt", user: "arcanist", level: 1, cost: 25, castTicks: 60, channel: false, cooldown: 0, rangeLabel: "30 m range" },
      { id: 13, name: "Muck Bolt", user: "creature", level: 1, cost: 0, castTicks: 45, channel: false, cooldown: 240, rangeLabel: "20 m range" },
    ],
  };
}

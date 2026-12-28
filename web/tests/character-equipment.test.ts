import { expect, test } from "bun:test";
import { committedEquipment, starterEquipment } from "../src/world/character-picker";
import { createLocalWorld } from "../src/world/local-world";
import { testCharacters } from "./support/local-characters";
import { localZoneModule } from "./support/local-zone-module";

test("the picker lists the items a character really has (#2034)", async () => {
  const kit = [{ slot: "Main hand", name: "Worn Shortsword" }, { slot: "Off hand", name: "Worn Buckler" }];
  expect(starterEquipment(0)).toEqual(kit);
  expect(starterEquipment(1)).toEqual([{ slot: "Main hand", name: "Worn Shortbow" }]);

  const characters = testCharacters();
  expect(committedEquipment(characters, "local-1")).toBeNull();
  const world = createLocalWorld(await localZoneModule(), characters);
  await world.source.join({ id: "local-1", classId: "warden", sex: "female" });
  world.source.leave();
  expect(committedEquipment(characters, "local-1")).toEqual(kit);
});

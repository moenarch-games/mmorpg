import { describe, expect, test } from "bun:test";
import type { GamepadLike } from "@moritzbrantner/input-bindings-web";
import sharedCatalog from "../../content/settings/input-actions.json";
import {
  contextStack,
  GAME_ACTION_REGISTRY,
  GAME_ACTION_REGISTRY_VERSION,
  GAME_ACTIONS,
  GameControls,
  type ControlScreen,
  type GameAction,
} from "../src/input/game-controls";

class FakeTarget {
  readonly #listeners = new Map<string, Set<(event: unknown) => void>>();
  hidden = false;
  visibilityState = "visible";

  addEventListener(type: string, listener: (event: unknown) => void): void {
    const listeners = this.#listeners.get(type) ?? new Set();
    listeners.add(listener);
    this.#listeners.set(type, listeners);
  }

  removeEventListener(type: string, listener: (event: unknown) => void): void {
    this.#listeners.get(type)?.delete(listener);
  }

  emit(type: string, event: unknown = {}): void {
    for (const listener of this.#listeners.get(type) ?? []) {
      listener(event);
    }
  }

  get listenerCount(): number {
    return [...this.#listeners.values()].reduce((total, listeners) => total + listeners.size, 0);
  }
}

class Frames {
  #callback: (() => void) | undefined;
  requestFrame(callback: () => void): unknown {
    this.#callback = callback;
    return 1;
  }
  cancelFrame(): void {
    this.#callback = undefined;
  }
  step(): void {
    this.#callback?.();
  }
}

function key(code: string, target?: unknown, repeat = false) {
  return { key: code, code, ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, repeat, target, preventDefault() {} };
}

/** A focused native control, as `closest` sees it. */
const nativeButton = { closest: (selector: string) => (selector.startsWith("button") ? {} : null) };
/** A button inside a native `<dialog>` (the game menu's). */
const dialogButton = { closest: (selector: string) => (selector.startsWith("button") || selector === "dialog" ? {} : null) };
const nativeSlider = { closest: (selector: string) => (selector.includes("role=slider") ? {} : null) };

function harness(initial: ControlScreen = { phase: "world", panelOpen: false }) {
  let screen = initial;
  let pads: GamepadLike[] = [];
  const actions: GameAction[] = [];
  const window = new FakeTarget();
  const document = new FakeTarget();
  const frames = new Frames();
  const holds: string[] = [];
  const controls = new GameControls({
    screen: () => screen,
    onAction: (action) => actions.push(action),
    onHold: (action, phase) => holds.push(`${action} ${phase}`),
  });
  const detach = controls.attach({ window, document, getGamepads: () => pads, frameScheduler: frames });
  return {
    controls,
    actions,
    holds,
    window,
    document,
    detach,
    setScreen(next: ControlScreen) {
      screen = next;
    },
    pad(axes: number[], pressed: number[] = []) {
      pads = [{
        index: 0,
        axes,
        buttons: Array.from({ length: 16 }, (_, index) => ({ pressed: pressed.includes(index), value: pressed.includes(index) ? 1 : 0 })),
      }];
      frames.step();
    },
    unplug() {
      pads = [];
      frames.step();
    },
  };
}

describe("MMORPG semantic controls", () => {
  test("the catalog is valid and every screen maps to an ordered context stack", () => {
    expect(() => harness()).not.toThrow();
    expect(contextStack({ phase: "selection", creating: true })).toEqual([
      { id: "selection" },
      { id: "creation", blocksLower: true },
    ]);
    expect(contextStack({ phase: "world", panelOpen: true }).map((layer) => layer.id)).toEqual(["world", "gameplay", "exploration", "panels"]);
  });

  test("WASD and arrows map to forward/backpedal and strafe; opposites cancel", () => {
    const app = harness();
    expect(app.controls.heldIntent()).toEqual({ forward: 0, strafe: 0, steering: false, rise: 0 });
    app.window.emit("keydown", key("KeyW"));
    app.window.emit("keydown", key("KeyD"));
    expect(app.controls.heldIntent()).toEqual({ forward: 1, strafe: 1, steering: true, rise: 0 });
    app.window.emit("keydown", key("ArrowDown"));
    app.window.emit("keydown", key("ArrowLeft"));
    expect(app.controls.heldIntent()).toEqual({ forward: 0, strafe: 0, steering: true, rise: 0 });
  });

  test("four-slot controls take priority over older shortcuts and leave Interact available", () => {
    const app = harness({ phase: "world", panelOpen: false, weaponDrawn: true, fight: true });
    for (const code of ["KeyR", "KeyF", "KeyE", "KeyQ", "KeyG", "ShiftLeft"]) {
      const event = code === "ShiftLeft" ? { ...key(code), key: "Shift", shiftKey: true } : key(code);
      app.window.emit("keydown", event);
      app.window.emit("keyup", event);
    }
    expect(app.actions).toEqual(["ability.slot1", "ability.slot2", "ability.slot3", "ability.slot4", "ui.talk", "move.roll"]);
  });

  test("a fighter can open either wheel, release a pad charge and retire it on unplug", () => {
    const app = harness({ phase: "world", panelOpen: false, weaponDrawn: true, fight: true });
    for (const code of ["KeyK", "KeyT"]) {
      app.window.emit("keydown", key(code));
      app.window.emit("keyup", key(code));
    }
    app.pad([0, 0], [6]);
    app.pad([0, 0], []);
    app.pad([0, 0], [6]);
    app.window.emit("gamepaddisconnected", { gamepad: { index: 0 } });
    app.pad([0, 0], [6]);
    app.unplug();
    expect(app.holds).toEqual([
      "wheel.context press", "wheel.context release", "wheel.fixed press", "wheel.fixed release",
      "combat.guard press", "combat.guard release", "combat.guard press", "combat.guard cancel",
      "combat.guard press", "combat.guard cancel",
    ]);
  });

  test("H toggles modes; exploration prevents Q and slots, E still interacts (#802)", () => {
    const app = harness();
    app.window.emit("keydown", key("KeyQ"));
    app.window.emit("keydown", key("Digit1"));
    app.window.emit("keydown", key("KeyE"));
    expect(app.controls.heldIntent()).toEqual({ forward: 0, strafe: 0, steering: false, rise: 0 });
    expect(app.actions).toEqual(["ui.talk"]);
    app.window.emit("keydown", key("KeyH"));
    app.setScreen({ phase: "world", panelOpen: false, weaponDrawn: true });
    app.window.emit("keyup", key("KeyQ"));
    app.window.emit("keyup", key("Digit1"));
    app.window.emit("keydown", key("KeyQ"));
    expect(app.actions).toEqual(["ui.talk", "combat.toggleWeapon", "combat.swing"]);
  });

  test("the gamepad drives the same semantic movement and one-shot actions as the keyboard", () => {
    const keyboard = harness();
    keyboard.window.emit("keydown", key("KeyS"));
    keyboard.window.emit("keydown", key("KeyA"));
    keyboard.window.emit("keydown", key("Space"));

    const gamepad = harness();
    gamepad.pad([-0.9, 0.9], [0]);

    expect(gamepad.controls.heldIntent()).toEqual(keyboard.controls.heldIntent());
    expect([...gamepad.actions].sort()).toEqual([...keyboard.actions].sort());
    gamepad.unplug();
    expect(gamepad.controls.heldIntent().steering).toBe(false);
  });

  test("the browser binds the shared catalog unchanged and adds only its screen and menu actions (#1284)", () => {
    const shared = sharedCatalog.actions as unknown as typeof GAME_ACTION_REGISTRY.actions;
    const ids = GAME_ACTION_REGISTRY.actions.map((action) => action.id);
    expect(new Set(ids).size).toBe(ids.length);
    expect(GAME_ACTION_REGISTRY.actions.slice(0, shared.length)).toEqual(shared);
    expect([...ids].sort()).toEqual([...GAME_ACTIONS].sort());
    expect(ids.slice(shared.length).sort()).toEqual(
      ["ui.cancelCreation", "ui.closePanel", "ui.creationAppearance", "ui.creationBack", "ui.creationContinue", "ui.enterWorld", "ui.gameMenu",
        "ui.keyDelete", "ui.keyDone", "ui.keyDown", "ui.keyLeft", "ui.keyPress", "ui.keyRight", "ui.keyUp", "ui.leaveWorld",
        "ui.nextCharacter", "ui.nextOption", "ui.panelClose", "ui.panelLess", "ui.panelMore", "ui.panelNext", "ui.panelPress", "ui.panelPrevious",
        "ui.previousCharacter", "ui.previousOption", "ui.talk", "ui.toggleAppearance", "ui.toggleDebug", "ui.toggleEquipment", "ui.toggleVendor"],
    );
    expect(GAME_ACTION_REGISTRY_VERSION).toBe(sharedCatalog.registryVersion);
    // Saved profiles name default bindings by id: the browser's `{action}.{index}` ids stay.
    expect(shared.find((action) => action.id === "move.jump")?.defaults?.map((binding) => binding.id)).toEqual(["move.jump.0", "move.jump.1"]);
  });

  test("L3 and RT open the character pane and the quest log, as natively (#1284)", () => {
    const app = harness();
    app.pad([0, 0], [10]);
    app.pad([0, 0], []);
    app.pad([0, 0], [7]);
    expect(app.actions).toEqual(["ui.toggleCharacter", "ui.toggleQuestLog"]);
  });

  test("Shift+digit reaches the second action-bar row (#294)", () => {
    const app = harness({ phase: "world", panelOpen: false, weaponDrawn: true });
    app.window.emit("keydown", { ...key("Digit1"), shiftKey: true });
    app.window.emit("keyup", { ...key("Digit1"), shiftKey: true });
    app.window.emit("keydown", { ...key("Digit0"), shiftKey: true });
    app.window.emit("keyup", { ...key("Digit0"), shiftKey: true });
    app.window.emit("keydown", key("Digit1"));
    expect(app.actions).toEqual(["ability.slot11", "ability.slot20", "ability.slot1"]);
  });

  test("one-shot actions dispatch once per press, never on key repeat", () => {
    const app = harness();
    app.window.emit("keydown", key("Space"));
    app.window.emit("keydown", key("Space", undefined, true));
    app.window.emit("keyup", key("Space"));
    // Tab no longer targets (#1318): it does nothing.
    app.window.emit("keydown", key("Tab"));
    app.window.emit("keydown", key("KeyF"));
    app.window.emit("keydown", key("KeyB"));
    app.window.emit("keydown", key("KeyC"));
    app.window.emit("keydown", key("KeyV"));
    app.window.emit("keydown", key("Enter"));
    app.window.emit("keydown", key("F3"));
    // F dodge-rolls since Shift reached the second action-bar row (#294).
    expect(app.actions).toEqual(["move.jump", "move.roll", "ui.toggleBags", "ui.toggleCharacter", "ui.toggleVendor", "ui.openChat", "ui.toggleDebug"]);
  });

  test("an open panel is a non-blocking overlay: it claims Escape while movement falls through", () => {
    const app = harness({ phase: "world", panelOpen: true });
    app.window.emit("keydown", key("KeyW"));
    app.window.emit("keydown", key("Escape"));
    expect(app.controls.heldIntent().forward).toBe(1);
    expect(app.actions).toEqual(["move.forward", "ui.closePanel"]);
    app.setScreen({ phase: "world", panelOpen: false });
    app.window.emit("keyup", key("Escape"));
    app.window.emit("keydown", key("Escape"));
    expect(app.actions.at(-1)).toBe("ui.gameMenu");
  });

  test("1–4 and the d-pad use ability slots; while casting, Escape still opens the menu (#636: right click cancels)", () => {
    const app = harness({ phase: "world", panelOpen: false, weaponDrawn: true });
    for (const code of ["Digit1", "Digit2", "Digit3", "Digit4"]) {
      app.window.emit("keydown", key(code));
    }
    expect(app.actions).toEqual(["ability.slot1", "ability.slot2", "ability.slot3", "ability.slot4"]);
    const pad = harness({ phase: "world", panelOpen: false, weaponDrawn: true });
    pad.pad([0, 0], [12, 15, 13, 14]);
    expect([...pad.actions].sort()).toEqual(["ability.slot1", "ability.slot2", "ability.slot3", "ability.slot4"]);
    expect(contextStack({ phase: "world", panelOpen: true, casting: true }).map((layer) => layer.id))
      .toEqual(["world", "gameplay", "exploration", "casting", "panels"]);
    const casting = harness({ phase: "world", panelOpen: false, casting: true });
    casting.window.emit("keydown", key("Escape"));
    expect(casting.actions).toEqual(["ui.gameMenu"]);
    casting.setScreen({ phase: "world", panelOpen: true, casting: true });
    casting.window.emit("keyup", key("Escape"));
    casting.window.emit("keydown", key("Escape"));
    expect(casting.actions.at(-1)).toBe("ui.closePanel");
  });

  test("character creation is modal over selection; gameplay keys do nothing outside the world", () => {
    const app = harness({ phase: "selection", creating: true });
    app.window.emit("keydown", key("Enter"));
    app.window.emit("keydown", key("KeyW"));
    app.window.emit("keydown", key("Escape"));
    expect(app.actions).toEqual(["ui.cancelCreation"]);
    expect(app.controls.heldIntent().steering).toBe(false);
    app.setScreen({ phase: "selection", creating: false });
    app.window.emit("keyup", key("Enter"));
    app.window.emit("keydown", key("Enter"));
    expect(app.actions.at(-1)).toBe("ui.enterWorld");
  });

  test("a pad walks the picker: the d-pad steps the roster or a creation step, A continues, B goes back (#1331)", () => {
    const app = harness({ phase: "selection", creating: false });
    for (const pressed of [13, 12, 9]) {
      app.pad([0, 0], [pressed]);
      app.pad([0, 0], []);
    }
    expect(app.actions).toEqual(["ui.nextCharacter", "ui.previousCharacter", "ui.enterWorld"]);
    const creating = harness({ phase: "selection", creating: true });
    for (const pressed of [13, 12, 0, 1, 9]) {
      creating.pad([0, 0], [pressed]);
      creating.pad([0, 0], []);
    }
    // Start does not enter the world while creating: the creation layer blocks selection.
    expect(creating.actions).toEqual(["ui.nextOption", "ui.previousOption", "ui.creationContinue", "ui.creationBack"]);
    creating.window.emit("keydown", key("Escape"));
    expect(creating.actions.at(-1)).toBe("ui.cancelCreation");
  });

  test("the on-screen name keyboard and an open section take the pad from the layers below (#1331)", () => {
    const typing = harness({ phase: "selection", creating: true, nameKeyboard: true });
    for (const pressed of [12, 13, 14, 15, 0, 1, 9]) {
      typing.pad([0, 0], [pressed]);
      typing.pad([0, 0], []);
    }
    typing.pad([0.9, 0], []);
    typing.pad([0, 0], []);
    expect(typing.actions).toEqual(["ui.keyUp", "ui.keyDown", "ui.keyLeft", "ui.keyRight", "ui.keyPress", "ui.keyDelete", "ui.keyDone", "ui.keyRight"]);

    const picker = harness({ phase: "selection", creating: false });
    for (const pressed of [2, 3]) {
      picker.pad([0, 0], [pressed]);
      picker.pad([0, 0], []);
    }
    expect(picker.actions).toEqual(["ui.toggleAppearance", "ui.toggleEquipment"]);
    picker.setScreen({ phase: "selection", creating: false, padPanel: true });
    for (const pressed of [12, 13, 14, 15, 0, 1]) {
      picker.pad([0, 0], [pressed]);
      picker.pad([0, 0], []);
    }
    // The open section blocks the roster's d-pad and Start.
    expect(picker.actions.slice(2)).toEqual(["ui.panelPrevious", "ui.panelNext", "ui.panelLess", "ui.panelMore", "ui.panelPress", "ui.panelClose"]);
  });

  test("native controls keep their own keys; focusing them releases held movement", () => {
    const app = harness();
    app.window.emit("keydown", key("Space", nativeButton));
    app.window.emit("keydown", key("Escape", dialogButton));
    app.window.emit("keydown", key("ArrowLeft", nativeSlider));
    app.window.emit("keydown", key("KeyW", { tagName: "INPUT", type: "text", isContentEditable: false }));
    expect(app.actions).toEqual([]);

    app.window.emit("keydown", key("KeyD"));
    app.document.emit("focusin", { target: nativeButton });
    // An overlay button does not stop running.
    expect(app.controls.heldIntent().strafe).toBe(1);
    app.document.emit("focusin", { target: nativeSlider });
    expect(app.controls.heldIntent().steering).toBe(false);
  });

  test("Escape from a focused toolbar or HUD button still closes the topmost panel (#1831)", () => {
    const app = harness({ phase: "world", panelOpen: true });
    app.window.emit("keydown", key("Escape", nativeButton));
    expect(app.actions).toEqual(["ui.closePanel"]);
  });

  test("movement still reaches gameplay while an overlay's button has focus", () => {
    const app = harness({ phase: "world", panelOpen: true });
    app.window.emit("keydown", key("KeyW", nativeButton));
    expect(app.controls.heldIntent().forward).toBe(1);
    expect(app.actions).toEqual(["move.forward"]);
  });

  test("leaving the screen, blur and hidden visibility retire held movement", () => {
    const app = harness();
    app.window.emit("keydown", key("KeyW"));
    app.controls.retire("leftWorld");
    expect(app.controls.heldIntent().steering).toBe(false);
    app.window.emit("keyup", key("KeyW"));

    app.window.emit("keydown", key("KeyA"));
    app.window.emit("blur");
    expect(app.controls.heldIntent().steering).toBe(false);

    app.window.emit("keydown", key("KeyD"));
    app.document.hidden = true;
    app.document.visibilityState = "hidden";
    app.document.emit("visibilitychange");
    expect(app.controls.heldIntent().steering).toBe(false);
  });

  test("detaching removes every listener and forgets held state", () => {
    const app = harness();
    app.window.emit("keydown", key("KeyW"));
    app.detach();
    expect(app.window.listenerCount).toBe(0);
    expect(app.document.listenerCount).toBe(0);
    expect(app.controls.heldIntent().steering).toBe(false);
  });
});

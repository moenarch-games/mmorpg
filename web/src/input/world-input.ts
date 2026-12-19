import type { Profile } from "@moritzbrantner/input-bindings";
import { requireElement } from "../page-shell";
import { cancelCast, minionCommand, useAbilitySlot, type MinionAction } from "../world/units/abilities";
import { padGuardLane } from "../world/units/shield-guard";
import { nextTabTarget } from "../world/units/targeting";
import type { WorldInput } from "../world/world-interaction";
import type { FreshFight } from "../world/fresh-fight";
import type { WorldView } from "../world/world-view";
import type { ZoneWorld } from "../world/world-source";
import { actionBindingLabels } from "./binding-labels";
import { GAME_ACTIONS, GameControls, type GameAction, type HeldAction, type HoldPhase, type ReleasedAction } from "./game-controls";
import { TouchControls, trackInputMode } from "./touch-controls";
import { mergeHeld } from "./touch-layout";

type InputHost = {
  current(): ZoneWorld | null;
  view(): WorldView | undefined;
  fight(): FreshFight | null;
  modal(): boolean;
  selection(): { creating: boolean; nameKeyboard: boolean; padPanel: boolean };
  selectionAction(action: GameAction): void;
  openMenu(): void;
  leave(): void;
  reset(): void;
};

/** Resolves keyboard, gamepad, touch and radial-wheel actions against the current screen. */
export function createWorldInput(host: InputHost) {
  let jumps = 0;
  let rolls = 0;
  let lastWeaponDrawn: boolean | null = null;
  // The Interact prompt names the working Interact and weapon toggle keys (#1649).
  let fightTalk: readonly string[] = [];
  let fightKeys: readonly string[] = [];
  let interactKeys: { talk: readonly string[]; sheathe: readonly string[] } = { talk: [], sheathe: [] };
  const controls = new GameControls({
    screen: () => {
      const world = host.current();
      const view = host.view();
      const viewer = world?.source.latestProjection()?.viewer;
      return world && view
        // A four-slot fighter always has the bound attack, secondary and slot controls.
        ? { phase: "world", panelOpen: view.panelOpen, fight: view.freshFight && !viewer?.dead, weaponDrawn: Boolean(viewer?.weaponDrawn) || view.freshFight,
          casting: Boolean(viewer?.cast) && !view.freshFight, settingsOpen: host.modal() }
        // A pending join is modal like creation: Escape cancels it.
        : { phase: "selection", ...host.selection(), settingsOpen: host.modal() };
    },
    onAction: (action) => runAction(action),
    onSwingUp: () => host.fight()?.weapon(false, "release"),
    onHold: (action, phase) => runHold(action, phase),
    onRelease: (action, phase) => runRelease(action, phase),
  });
  // Touch (#434): the same semantic actions from a thumbstick, face-button chords and context buttons.
  trackInputMode(document.documentElement, window);
  const chatFrame = requireElement<HTMLElement>("#chat");
  const touchControls = new TouchControls(requireElement<HTMLElement>("#touch-controls"), {
    fight: host.fight,
    onAction: (action) => {
      if (host.current() && !host.modal()) {
        runAction(action);
      }
    },
    // A lifted face reports its slot's release like the key-up (#485); under Settings it is retired.
    onRelease: (action, phase) => runRelease(action, host.modal() ? "cancel" : phase),
    onInteract: () => host.view()?.interaction.touchInteract(),
    onSettings: () => requireElement<HTMLButtonElement>("#world-settings").click(),
    onReset: host.reset,
    // On phones chat is collapsed to this button; it shows while its field has focus.
    onChat: () => {
      chatFrame.dataset.touchOpen = "true";
      host.view()?.openChat();
    },
    context: () => {
      // The touch controls update only during a frame of an entered world.
      return host.view()!.interaction.touchContext();
    },
    facesKey: () => host.view()!.hotbarKey,
    faces: () => host.view()!.hotbarFaces(),
  });
  chatFrame.addEventListener("focusout", () => {
    delete chatFrame.dataset.touchOpen;
  });

  function worldInput(): WorldInput {
    const pads = typeof navigator.getGamepads === "function" ? navigator.getGamepads() : [];
    return { held: mergeHeld(controls.heldIntent(), touchControls.heldIntent()), jumps, rolls, padGuard: padGuardLane(pads) };
  }

  function runAction(action: GameAction): void {
    const world = host.current();
    const worldView = host.view();
    if (!world || !worldView) {
      host.selectionAction(action);
      return;
    }
    if (world.arena && (action === "ui.toggleBags" || action === "ui.toggleVendor" || action === "ui.toggleWorldMap" ||
      action === "ui.toggleQuestLog" || action === "ui.talk" || action === "player.releaseSpirit")) {
      return;
    }
    switch (action) {
      case "move.forward":
      case "move.back":
      case "move.strafeLeft":
      case "move.strafeRight":
      case "move.descend":
        return;
      case "move.jump":
        // The outbox sends one Jump per counted press; the zone decides whether it lifts off.
        jumps += 1;
        return;
      case "move.roll":
        // Likewise one Roll per counted press (#516); the zone decides whether the roll starts.
        rolls += 1;
        return;
      case "target.next":
        if (worldView.freshFight) { return; }
        worldView.queueIntent((projection) => {
          const target = nextTabTarget(projection);
          return target ? { kind: "select-target", target } : null;
        });
        return;
      case "combat.toggleWeapon":
        worldView.interaction.toggleWeapon();
        return;
      case "combat.swing":
        if (worldView.freshFight) { host.fight()?.weapon(false, "press"); return; }
        worldView.interaction.swing();
        return;
      case "ability.slot1":
      case "ability.slot2":
      case "ability.slot3":
      case "ability.slot4":
      case "ability.slot5":
      case "ability.slot6":
      case "ability.slot7":
      case "ability.slot8":
      case "ability.slot9":
      case "ability.slot10":
      case "ability.slot11":
      case "ability.slot12":
      case "ability.slot13":
      case "ability.slot14":
      case "ability.slot15":
      case "ability.slot16":
      case "ability.slot17":
      case "ability.slot18":
      case "ability.slot19":
      case "ability.slot20": {
        const slot = Number(action.slice("ability.slot".length));
        if (worldView.freshFight) { host.fight()?.slot(slot - 1, "press"); return; }
        worldView.interaction.pressSlot(slot);
        return;
      }
      case "combat.cancelCast":
        if (worldView.freshFight) { host.fight()?.cancel(); return; }
        worldView.queueIntent(cancelCast);
        return;
      case "minions.attack":
      case "minions.defend":
      case "minions.follow":
      case "minions.retreat": {
        if (worldView.freshFight) { return; }
        const order = action.slice("minions.".length) as MinionAction;
        worldView.queueIntent((projection) => minionCommand(order, projection));
        return;
      }
      case "player.releaseSpirit":
        worldView.queueIntent((projection) => (projection.viewer.dead ? { kind: "release-spirit" } : null));
        return;
      case "ui.toggleBags":
        worldView.toggleBags();
        return;
      case "ui.toggleCharacter":
        worldView.toggleCharacter();
        return;
      case "ui.toggleVendor":
        worldView.toggleVendor();
        return;
      case "ui.talk":
        worldView.interaction.interact();
        return;
      case "ui.toggleWorldMap":
        worldView.toggleWorldMap();
        return;
      case "ui.toggleQuestLog":
        worldView.toggleQuestLog();
        return;
      case "ui.openChat":
        worldView.openChat();
        return;
      case "ui.closePanel":
        if (!worldView.closeWorldMap() && !worldView.closeLoot() && !worldView.closeVendor() && !worldView.closeQuestDialog()
          && !worldView.closeQuestLog() && !worldView.closeCharacter()) {
          worldView.closeBags();
        }
        return;
      case "ui.gameMenu":
        host.openMenu();
        return;
      case "ui.leaveWorld":
        // The touch menu's direct route; the keyboard reaches it through the game menu (#636).
        host.leave();
        return;
      case "ui.toggleDebug":
        worldView.toggleOverlay();
        return;
    }
  }
  /**
   * A pressed ability slot's release (#414): the zone reads it only for an experimental graph's
   * hold-to-charge and chord triggers. Every retirement (blur, Settings, a panel, profile or screen
   * change) is sent as retired, so a held charge never acts on it.
   */
  function runRelease(action: ReleasedAction, phase: Exclude<HoldPhase, "press">): void {
    const world = host.current();
    const worldView = host.view();
    if (!world || !worldView) {
      return;
    }
    const slot = Number(action.slice("ability.slot".length));
    if (worldView.freshFight) { host.fight()?.slot(slot - 1, phase); return; }
    // A held power shot fires on its deliberate release, ahead of the release report (#607).
    worldView.interaction.releaseSlot(slot, phase === "cancel");
    const catalog = world.catalog;
    worldView.queueIntent((projection) => {
      const use = useAbilitySlot(slot, projection, catalog);
      return use?.kind === "use-ability" ? { kind: "release-ability", ability: use.ability, retired: phase === "cancel" } : null;
    });
  }
  /**
   * Held gestures. The shield guard (#156) is raised while its key is held and lowered by release or
   * any retirement. The held directed Heroic Strike (#154): press starts aiming, a deliberate release in the open
   * world sends one strike, and every retirement (blur, Settings, profile or screen change) or an
   * open panel cancels it without a strike.
   */
  function runHold(action: HeldAction, phase: HoldPhase): void {
    const worldView = host.view();
    if (!worldView) { return; }
    const open = host.current() !== null && !host.modal() && !worldView.panelOpen;
    switch (action) {
      case "combat.directedStrike":
        if (worldView.freshFight) { return; }
        if (!open || phase === "cancel") {
          worldView.interaction.cancelDirectedStrike();
        } else if (phase === "press") {
          worldView.interaction.beginDirectedStrike();
        } else {
          worldView.interaction.releaseDirectedStrike();
        }
        return;
      case "combat.guard":
        if (worldView.freshFight) { host.fight()?.weapon(true, open ? phase : "cancel"); return; }
        // Release and every retirement lower the guard; only a press in the open world raises it.
        if (phase === "press" && open) {
          worldView.interaction.beginGuard();
        } else {
          worldView.interaction.endGuard();
        }
        return;
      case "wheel.fixed":
      case "wheel.context": {
        // Radial wheels (#653): a press in the open world opens one; a release flicks, keeps a tapped
        // wheel open, or cancels; every retirement cancels without an action.
        if (phase === "press") {
          if (open) { worldView.interaction.pressWheel(action === "wheel.fixed" ? "fixed" : "context"); }
        } else {
          worldView.interaction.releaseWheel(phase === "cancel" || !open);
        }
        return;
      }
    }
  }

  /**
   * A wheel's chosen action (#653), by the semantic id its own key has: it runs exactly as that key
   * would (a slot is used at once, as an action-bar click), and the zone validates the command.
   */
  function runWheelAction(id: string): void {
    const worldView = host.view();
    if (!host.current() || !worldView) { return; }
    if (id === "combat.swing" && worldView.freshFight) {
      const fight = host.fight();
      fight?.weapon(false, "press");
      fight?.weapon(false, "release");
    } else if (id === "target.clear") {
      worldView.queueIntent(() => ({ kind: "select-target", target: null }));
    } else if (id.startsWith("emote.")) {
      const emote = id.slice("emote.".length) as "wave" | "bow" | "cheer" | "laugh" | "point";
      worldView.queueIntent(() => ({ kind: "emote", emote }));
    } else if (id.startsWith("ability.slot")) {
      const slot = Number(id.slice("ability.slot".length));
      if (worldView.freshFight) {
        const fight = host.fight();
        fight?.slot(slot - 1, "press");
        fight?.slot(slot - 1, "release");
      } else {
        worldView.interaction.useSlot(slot);
      }
    } else if ((GAME_ACTIONS as readonly string[]).includes(id)) {
      runAction(id as GameAction);
    }
  }

  controls.attach({ window, document });
  return {
    sample: worldInput,
    wheelAction: runWheelAction,
    retire: controls.retire.bind(controls),
    resetTouch: () => touchControls.reset(),
    bind(profile: Profile) {
      controls.setProfile(profile);
      host.view()?.setDirectedBinding(actionBindingLabels("combat.directedStrike", profile));
      fightTalk = actionBindingLabels("ui.talk", profile, true);
      fightKeys = (["ability.slot1", "ability.slot2", "ability.slot3", "ability.slot4"] as const)
        .map(action => actionBindingLabels(action, profile, true).find(key => !key.startsWith("Pad ")) ?? "");
      interactKeys = { talk: actionBindingLabels("ui.talk", profile), sheathe: actionBindingLabels("combat.toggleWeapon", profile) };
    },
    setMenu(menu: Parameters<TouchControls["setMenu"]>[0]) {
      touchControls.setMenu(menu);
    },
    update(view: WorldView) {
      if (view.freshFight) { host.fight()?.setSlotKeys(fightKeys); }
      view.setInteractBindings(view.freshFight ? fightTalk : interactKeys.talk, interactKeys.sheathe);
      if (!view.freshFight && lastWeaponDrawn !== null && lastWeaponDrawn !== view.weaponDrawn) {
        controls.retire("weaponModeChanged");
        touchControls.reset();
      }
      lastWeaponDrawn = view.weaponDrawn;
      touchControls.update();
    },
  };
}

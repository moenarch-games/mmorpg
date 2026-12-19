import * as THREE from "three";
import type { WorldCommand } from "../command-wire";
import { sameEntity, type EntityRef } from "../entity-ref";
import type { QuestSheet, ProjectionView, StrikeHeight } from "../replication";
import { viewerIndex } from "../replication";
import type { WheelPreferences } from "../settings/preferences";
import { touchContext, type TouchContext } from "../input/touch-layout";
import type { ContentCatalog } from "./catalog";
import { interactPress, interactPrompt, nextInteraction, type InteractPress, type InteractPrompt } from "./interaction";
import type { MovementInput } from "./movement-outbox";
import { cameraRules, movementInput, pointerOwner, type CameraMode, type DragMode, type HeldIntent, type OrbitCamera, type PointerOwner } from "./orbit-camera";
import type { SharedUnits } from "./unit-presenter";
import { abilitySlots, cancelCast, useAbilitySlot } from "./units/abilities";
import type { ChatFrame } from "./units/chat-frame";
import type { ClassHud } from "./units/class-hud";
import { canStrikeDirected, directedStrikeCommand, HEROIC_STRIKE_ABILITY } from "./units/directed-strike";
import type { LootPanel } from "./units/loot-panel";
import { MouseOwnerInput, type EndedGesture, type WheelKindName } from "./units/mouse-owner";
import { PowerDrawInput } from "./units/power-draw";
import type { QuestPanel } from "./units/quest-panel";
import { ShieldGuardHold, canGuard, guardCommand } from "./units/shield-guard";
import { PointerClick } from "./units/targeting";
import type { VendorPanel } from "./units/vendor-panel";
import type { WorldPicking } from "./units/world-picking";

/** `padGuard` is the lane a pad holding the guard trigger aims, or `null` (#156); `rolls` counts dodge-roll presses (#516) like `jumps`. */
export type WorldInput = { held: HeldIntent; jumps: number; rolls?: number; padGuard?: StrikeHeight | null };

/**
 * Where the opt-in radial wheel usage counters (#653, Atlas 5.2.i653-2) live: this browser's local
 * storage only, as JSON (opens, picks, cancels per wheel; milliseconds per mouse owner). Nothing is
 * ever sent; read or copy it from the browser's storage tools.
 */
export const WHEEL_USAGE_KEY = "mmorpg.wheelUsage.v1";

function readWheelUsage(): string | null {
  try {
    return localStorage.getItem(WHEEL_USAGE_KEY);
  } catch {
    return null;
  }
}

/** A targeting or attack intent, resolved against the latest projection when it is sent. */
export type Intent = (projection: ProjectionView) => WorldCommand | null;

type Drag = { pointerId: number; x: number; y: number; mode: Exclude<DragMode, "none"> };

type InteractionHost = {
  canvas: HTMLCanvasElement;
  camera: THREE.PerspectiveCamera;
  classHud: ClassHud;
  loot: LootPanel;
  vendor: VendorPanel;
  quests: QuestPanel;
  chat: ChatFrame;
  readonly orbit: OrbitCamera;
  readonly projection: ProjectionView | null;
  readonly catalog: ContentCatalog | null;
  readonly arena: boolean;
  readonly panelOpen: boolean;
  readonly reliefAt: ((x: number, z: number) => number) | null;
  readonly units: SharedUnits | undefined;
  readonly seconds: number;
  requireFreeHands(): boolean;
  pick(event: PointerEvent, centred: boolean): ReturnType<WorldPicking["pick"]>;
  queue(intent: Intent, onSent?: (sequence: number | null) => void): void;
};

/** Owns pointer capture, gestures and selection intents in an attached world. */
export class WorldInteraction {
  /** Look-drag multiplier from Settings; 1 is the default sensitivity. */
  #lookSensitivity = 1;
  /** The shared Interact ladder's answer for the touch button (#1252), kept per projection and quest sheet. */
  #touchNext: { projection: ProjectionView | null; sheet: QuestSheet | null; next: InteractPress | null } = { projection: null, sheet: null, next: null };
  /** The Interact prompt (#1649), read once per projection, quest sheet and key labels. */
  #prompt: { projection: ProjectionView | null; sheet: QuestSheet | null; interactKey: string | undefined; sheatheKey: string | undefined; prompt: InteractPrompt | null } = { projection: null, sheet: null, interactKey: undefined, sheatheKey: undefined, prompt: null };
  /** Mouse-look travel since a captured left press; past a few pixels the press is no click. */
  #lockedTravel = 0;
  readonly #primaryClick = new PointerClick(0);
  #pendingNpc: { target: EntityRef; sequence: number } | null = null;
  #cameraMode: CameraMode = { kind: "free-look" };
  #pointerOwner: PointerOwner = "interface";
  #locked = false;
  /** A held Aimed or Piercing Shot draw (#607): shown locally, sent on the key's release. */
  readonly #powerDraw = new PowerDrawInput({
    prepare: (ability) => this.host.units?.prepare(ability, this.host.seconds),
    abandon: () => this.host.units?.abandonPreparation(),
    send: (ability) => this.host.queue(
      () => ({ kind: "use-ability", ability, target: null, facing: this.#aimFacing() }),
      () => this.host.units?.preparedSent(this.host.seconds),
    ),
  });
  #drag: Drag | null = null;
  /** Fingers on the canvas, and the spread of a two-finger pinch zoom in progress (#434). */
  readonly #touches = new Map<number, { x: number; y: number }>();
  #pinch: number | null = null;
  /** A held shield guard whose lane follows the pointer (#156). */
  readonly #guardHold = new ShieldGuardHold();
  /** Who owns the mouse (#636): free look, focus, or a held strike or guard aimed with it (#154). */
  readonly #mouse = new MouseOwnerInput();
  /** The manual aim's expected landing marker (#649), made on the first aim. */
  #aimLanding: HTMLElement | null = null;
  /** Pointer Lock this view released itself, so its `pointerlockchange` opens no menu. */
  #releasingLock = false;
  /** A left press in released free look: its click selects under the cursor, or recaptures. */
  #recaptureClick = false;
  /** Called when the browser takes Pointer Lock away (its Escape): the game menu opens (#636). */
  onPointerLockLost: (() => void) | null = null;
  /** Runs a radial wheel's chosen action (#653) by its semantic id, as its own key would. */
  onWheelAction: ((id: string) => void) | null = null;
  /** Radial wheels (#653): Settings → Wheels. */
  #wheels: WheelPreferences = { enabled: false, countUsage: false, sectors: [] };
  /** When the open wheel's key went down: a quick tap keeps it open for a click. */
  #wheelPressedAt = 0;
  /** The open wheel's overlay, made on the first wheel, and the sectors it shows. */
  #wheelElement: HTMLElement | null = null;
  #wheelShown: string | null = null;
  /** When the opt-in usage counters were last stored. */
  #usageSavedAt = 0;
  #movementFacing = 0;

  constructor(private readonly host: InteractionHost) {}

  get cameraMode(): CameraMode { return this.#cameraMode; }
  get pointerOwner(): PointerOwner { return this.#pointerOwner; }
  get wheelOpen(): boolean { return this.#mouse.owner() === "wheel"; }
  get aiming(): boolean { return this.#mouse.owner() === "aim"; }

  /** Resets transient targeting when the view changes worlds. */
  resetPicking(): void { this.#pendingNpc = null; }

  /** Resets gestures and steering before a fresh attachment or after the old one leaves. */
  resetControls(projection: ProjectionView | null): void {
    this.#guardHold.end();
    this.#cameraMode = { kind: "free-look" };
    this.#updatePointerOwner();
    const own = projection ? viewerIndex(projection) : -1;
    this.#movementFacing = projection && own >= 0 ? projection.units.facing(own) : this.host.orbit.facing();
    this.#endDrag();
    this.#pendingNpc = null;
  }

  updateGuard(lane: StrikeHeight | null): void {
    this.#guardHold.aimWithPad(lane);
    if (this.#guardHold.active) {
      this.#sendGuardLane();
    }
  }

  observe(projection: ProjectionView, catalog: ContentCatalog): void {
    this.#powerDraw.observe(projection, this.host.panelOpen);
    this.#mouse.setFocus(this.#cameraMode.kind === "focused");
    // Death or a stun ends a held gesture without firing (#636).
    this.#gestureEnded(this.#mouse.observe(projection));
    // Death already lowered the guard in the zone; a later life needs a new press.
    if (projection.viewer.dead) {
      this.#guardHold.end();
    }
    const pendingNpc = this.#pendingNpc;
    if (pendingNpc && projection.acknowledgedSequence >= pendingNpc.sequence) {
      this.#pendingNpc = null;
      if (sameEntity(projection.viewer.target, pendingNpc.target) && !projection.viewer.weaponDrawn) {
        if (catalog.vendors.has(pendingNpc.target.id)) {
          if (!this.host.vendor.open) {
            this.host.vendor.toggle();
          }
        } else if ([...catalog.quests.values()].some((quest) => quest.giver === pendingNpc.target.id || quest.ender === pendingNpc.target.id)) {
          if (!this.host.quests.dialogOpen) {
            this.host.quests.toggleDialog();
          }
        }
      }
    }
    // An open panel ends a held gesture without firing (#636).
    if (this.host.panelOpen) { this.releasePointerLock(); if (this.#mouse.gesture) { this.interruptGesture(); } }
  }

  positionOverlays(projection: ProjectionView, unitsPerMetre: number, deltaSeconds: number, now: number): void {
    this.#showAimLanding(projection, unitsPerMetre);
    // The opt-in wheel usage counters (#653): time under each mouse owner, stored every 10 s.
    if (this.#wheels.countUsage) {
      this.#saveWheelUsage(this.#mouse.countUsage(Math.min(deltaSeconds, 1) * 1000), Math.max(now, 1));
    }
  }

  setLookInversion(invert: boolean): void {
    this.host.orbit.setLookInversion(invert);
  }

  /** Applies the Settings look sensitivity to later camera drags. */
  setLookSensitivity(multiplier: number): void {
    if (Number.isFinite(multiplier) && multiplier > 0) {
      this.#lookSensitivity = multiplier;
    }
  }

  /** The directed-strike action was pressed: start aiming when the viewer is a living Warden. */
  beginDirectedStrike(): void {
    const projection = this.host.projection;
    if (!projection || !this.host.catalog || !canStrikeDirected(projection, this.host.catalog)) {
      return;
    }
    // The most recent press owns the mouse (Atlas 5.2.37): the sword lowers a held guard. An aim or
    // wheel keeps the mouse, and the press does nothing.
    const begin = this.#mouse.beginHold("strike");
    if (!begin.started) { return; }
    this.#gestureEnded(begin.preempted);
    this.#powerDraw.cancel();
    this.#updatePointerOwner();
    this.host.classHud.showStrikeAim(this.#mouse.aim().strike);
    // The sword winds up while the player aims (Atlas 6.6.10), toward the aimed slash (#582);
    // only the zone's strike swings it.
    this.host.units?.prepare(HEROIC_STRIKE_ABILITY, this.host.seconds);
    this.#aimWindUp();
  }

  /** The held directed strike's wind-up shows the slash toward its current aim (#582). */
  #aimWindUp(): void {
    const aim = this.#mouse.aim().strike;
    if (aim) {
      this.host.units?.aimPreparation(aim);
    }
  }

  /** A deliberate release sends one directed strike toward the view's heading; the zone resolves it. */
  releaseDirectedStrike(): void {
    const aim = this.#mouse.aim().strike;
    const fires = this.#mouse.releaseHold("strike");
    this.host.classHud.showStrikeAim(null);
    this.#updatePointerOwner();
    const catalog = this.host.catalog;
    if (!fires || !aim || !catalog) {
      // A cancelled, preempted or interrupted hold's key: nothing fires (5.2.37).
      if (!this.#mouse.gesture) { this.host.units?.abandonPreparation(); }
      return;
    }
    const facing = this.host.orbit.facing();
    // The Warden turns to strike; later movement keeps that heading until steered.
    this.#movementFacing = facing;
    this.#queuePrepared((projection) => directedStrikeCommand(projection, catalog, facing, aim));
  }

  /** Blur, menus, retired input: no strike, and no wind-up. */
  cancelDirectedStrike(): void {
    if (this.#mouse.owner() === "strike") {
      this.#gestureEnded(this.#mouse.interrupt());
    }
  }

  /** A gesture ended without firing (#636): its aim display, wind-up or raised guard goes. */
  #gestureEnded(ended: EndedGesture): void {
    if (ended === "strike") {
      this.host.classHud.showStrikeAim(null);
      this.host.units?.abandonPreparation();
    } else if (ended === "aim") {
      this.host.units?.abandonPreparation();
      this.#aimEnded();
    } else if (ended === "guard") {
      this.#lowerGuard();
    }
    this.#updatePointerOwner();
  }

  /** Ends whatever gesture owns the mouse without firing: a menu, a panel, focus or lock loss. */
  interruptGesture(): void {
    this.#gestureEnded(this.#mouse.interrupt());
  }

  /** Follows the Settings choice of the camera during a strike or guard hold (#636). */
  setHoldCamera(value: "locked" | "free"): void {
    this.#mouse.setHoldCamera(value);
  }

  /** Follows the Settings choice of how a manual aim throws (#649). */
  setAimStyle(value: "hold" | "armed"): void {
    this.#mouse.setAimStyle(value);
  }

  /**
   * Follows Settings → Wheels (#653): wheels on, the fixed wheel's sectors, and the opt-in usage
   * counters, kept only in this browser's local storage under `WHEEL_USAGE_KEY`.
   */
  setWheels(wheels: WheelPreferences): void {
    if (wheels.countUsage !== this.#wheels.countUsage) {
      if (wheels.countUsage) {
        this.#mouse.setUsageCounting(readWheelUsage() ?? "");
      } else {
        this.#saveWheelUsage(this.#mouse.countUsage(0));
        this.#mouse.setUsageCounting(null);
      }
    }
    this.#wheels = wheels;
    if (!wheels.enabled && this.#mouse.owner() === "wheel") { this.interruptGesture(); }
  }

  /** A wheel key went down (#653): with wheels on, the fixed or context wheel takes the mouse. */
  pressWheel(kind: WheelKindName): void {
    const projection = this.host.projection;
    if (!this.#wheels.enabled || !projection) { return; }
    if (this.#mouse.openWheel(kind, this.#wheels.sectors, projection)) {
      this.#powerDraw.cancel();
      this.#wheelPressedAt = performance.now();
    }
    this.#updatePointerOwner();
  }

  /** The wheel key went up (or was `retired`): a flick runs its action; a tap keeps it open. */
  releaseWheel(retired: boolean): void {
    const release = this.#mouse.releaseWheel(performance.now() - this.#wheelPressedAt, retired);
    if (release.outcome === "pick" && release.action !== null) { this.onWheelAction?.(release.action); }
    this.#updatePointerOwner();
  }

  /** The open wheel (#653) over the canvas centre, its pointed-at sector lit; hidden otherwise. */
  #showWheel(): void {
    const projection = this.host.projection;
    const view = projection ? this.#mouse.wheel(projection) : null;
    if (!view) {
      this.#wheelElement?.setAttribute("hidden", "");
      this.#wheelShown = null;
      return;
    }
    if (!this.#wheelElement) {
      this.#wheelElement = document.createElement("div");
      this.#wheelElement.className = "pie-wheel";
      this.#wheelElement.setAttribute("aria-hidden", "true");
      (this.host.canvas.parentElement ?? document.body).append(this.#wheelElement);
    }
    const wheel = this.#wheelElement;
    const shown = JSON.stringify(view.sectors);
    if (shown !== this.#wheelShown) {
      this.#wheelShown = shown;
      const radius = 118;
      wheel.replaceChildren(...view.sectors.map((sector, index) => {
        const turn = (index / view.sectors.length) * Math.PI * 2;
        const label = document.createElement("span");
        label.className = "pie-wheel-sector";
        label.textContent = sector?.label ?? "—";
        label.toggleAttribute("data-empty", !sector);
        label.style.transform = `translate(-50%, -50%) translate(${Math.sin(turn) * radius}px, ${-Math.cos(turn) * radius}px)`;
        return label;
      }));
    }
    const rect = this.host.canvas.getBoundingClientRect();
    wheel.style.left = `${rect.left + rect.width / 2}px`;
    wheel.style.top = `${rect.top + rect.height / 2}px`;
    wheel.dataset.kind = view.kind;
    [...wheel.children].forEach((child, index) => child.classList.toggle("lit", index === view.highlight));
    wheel.removeAttribute("hidden");
  }

  /** Stores the counters' JSON at most every 10 s, or at once with `now` 0; local only. */
  #saveWheelUsage(json: string | undefined, now = 0): void {
    if (json === undefined || (now !== 0 && now - this.#usageSavedAt < 10_000)) { return; }
    this.#usageSavedAt = now;
    try {
      localStorage.setItem(WHEEL_USAGE_KEY, json);
    } catch {
      // Storage refused (private mode, quota): the counters keep counting in memory.
    }
  }

  /** Explicitly enter/leave combat mode; the zone owns the resulting state (#802). */
  toggleWeapon(): void {
    const projection = this.host.projection;
    if (!projection || projection.viewer.dead) { return; }
    this.interruptGesture();
    this.cancelPowerDraw();
    this.#lowerGuard();
    const drawn = !projection.viewer.weaponDrawn;
    this.host.queue(() => ({ kind: "set-weapon-drawn", drawn }));
  }

  /**
   * One weapon swing where the character faces (#517): Q, gamepad X or the touch Attack pill (the
   * left mouse button selects since #636). The zone resolves what it hits; the dead swing nothing.
   */
  swing(): void {
    if (!this.host.projection || this.host.projection.viewer.dead) {
      return;
    }
    this.#powerDraw.cancel();
    // The camera's pitch aims the slash high or low (#1319).
    const aim = this.host.orbit.swingAim;
    this.host.queue(() => ({ kind: "swing", facing: this.#movementFacing, aim }));
  }

  /**
   * Uses action-bar slot `slot` (1–20); the viewer winds up at once while the zone decides. The
   * command carries the camera's heading (#884), so a cast after orbiting the camera fires where
   * the player looks rather than along the facing the last move left.
   */
  useSlot(slot: number): void {
    this.#powerDraw.cancel();
    this.#queuePrepared((projection) => (this.host.catalog ? useAbilitySlot(slot, projection, this.host.catalog, this.#aimFacing()) : null));
  }

  /** The heading an ability fires along (#884): the camera's; the character keeps it afterwards. */
  #aimFacing(): number {
    this.#movementFacing = this.host.orbit.facing();
    return this.#movementFacing;
  }

  /**
   * A held input (a key, pad button or touch face) pressed `slot`: a power shot draws and waits for
   * the release (#607, whichever slot holds it); anything else is used at once. An empty slot does
   * nothing.
   */
  pressSlot(slot: number): void {
    const projection = this.host.projection;
    const ability = projection && this.host.catalog ? abilitySlots(projection, this.host.catalog)[slot - 1] : undefined;
    if (!projection || !ability) {
      return;
    }
    // The bomb takes a temporary shoulder-camera aim (#649); a press while another gesture owns the
    // mouse does nothing.
    const aim = this.#mouse.pressAim(slot, ability.id, projection, this.host.panelOpen);
    if (aim !== "use") {
      if (aim === "aim") { this.#beginAim(ability.id); }
      return;
    }
    if (!this.#powerDraw.press(slot, ability.id, projection, this.host.panelOpen)) {
      this.useSlot(slot);
    }
  }

  /** `slot`'s held input went up; a deliberate release sends the drawn shot or the aimed throw once. */
  releaseSlot(slot: number, retired: boolean): void {
    const aiming = this.#mouse.owner() === "aim";
    const thrown = this.#mouse.releaseAim(slot, retired);
    if (thrown !== undefined) {
      this.#throwAimed(thrown);
    } else if (aiming && this.#mouse.owner() !== "aim") {
      this.#gestureEnded("aim");
    }
    this.#powerDraw.release(slot, retired);
  }

  /**
   * A manual aim began (#649): the mouse steers the same shoulder camera, which leaves the focused
   * target (still selected) until the aim ends. Captured motion keeps the cursor from the edges.
   */
  #beginAim(ability: number): void {
    this.#powerDraw.cancel();
    this.host.units?.prepare(ability, this.host.seconds);
    if (document.pointerLockElement !== this.host.canvas) {
      void this.host.canvas.requestPointerLock().catch(() => {});
    }
    this.#updatePointerOwner();
  }

  /** Throws the aimed `ability` along the camera's heading; the zone decides its flight and hits. */
  #throwAimed(ability: number): void {
    this.#movementFacing = this.host.orbit.facing();
    const projection = this.host.projection;
    const index = projection && this.host.catalog
      ? abilitySlots(projection, this.host.catalog).findIndex((held) => held?.id === ability) : -1;
    if (index >= 0) { this.useSlot(index + 1); }
    this.#aimEnded();
  }

  /** The aim's landing marker goes, and a focus gets its free cursor back. */
  #aimEnded(): void {
    this.#aimLanding?.setAttribute("hidden", "");
    if (this.#cameraMode.kind === "focused") { this.releasePointerLock(); }
    this.#updatePointerOwner();
  }

  /** The aim's expected landing (#649), drawn over the ground ahead: a non-authoritative aid. */
  #showAimLanding(projection: ProjectionView, unitsPerMetre: number): void {
    if (this.#mouse.owner() !== "aim") { return; }
    const landing = this.#mouse.aimLanding(projection, this.host.orbit.facing());
    if (!landing) { return; }
    if (!this.#aimLanding) {
      this.#aimLanding = document.createElement("span");
      this.#aimLanding.className = "aim-landing";
      this.#aimLanding.setAttribute("aria-hidden", "true");
      (this.host.canvas.parentElement ?? document.body).append(this.#aimLanding);
    }
    const [x, y, z] = landing;
    const relief = this.host.reliefAt?.(x, z) ?? 0;
    const point = new THREE.Vector3(x / unitsPerMetre, (y + relief) / unitsPerMetre, z / unitsPerMetre).project(this.host.camera);
    const rect = this.host.canvas.getBoundingClientRect();
    this.#aimLanding.style.left = `${rect.left + ((point.x + 1) / 2) * rect.width}px`;
    this.#aimLanding.style.top = `${rect.top + ((1 - point.y) / 2) * rect.height}px`;
    this.#aimLanding.toggleAttribute("hidden", point.z > 1);
  }

  /** Escape drops a held draw before any other meaning; `true` if it did. */
  cancelPowerDraw(): boolean {
    return this.#powerDraw.cancel();
  }

  /**
   * Queues an attack whose local wind-up (Atlas 6.6.10) starts as it is built and waits for the
   * zone's answer once sent. Nothing to send lets the wind-up go. Presentation only.
   */
  #queuePrepared(intent: Intent): void {
    this.host.queue((projection) => {
      const command = intent(projection);
      const units = this.host.units;
      if (command?.kind === "use-ability" || command?.kind === "directed-strike") {
        units?.prepare(command.ability, this.host.seconds);
        if (command.kind === "directed-strike") {
          units?.aimPreparation(command.aim);
        }
      } else {
        units?.abandonPreparation();
      }
      return command;
    }, () => this.host.units?.preparedSent(this.host.seconds));
  }

  /**
   * The guard action was pressed (#156): a living Warden raises the shield in the middle lane, and
   * mouse motion moves it. The press supersedes an unreleased strike preparation, which never fires.
   */
  beginGuard(): void {
    const projection = this.host.projection;
    if (!projection || !canGuard(projection)) {
      return;
    }
    const begin = this.#mouse.beginHold("guard");
    if (!begin.started) { return; }
    this.#gestureEnded(begin.preempted);
    this.#powerDraw.cancel();
    this.#guardHold.begin();
    this.#updatePointerOwner();
    this.#sendGuardLane();
  }

  /** A release or any retirement lowers the guard the zone holds. */
  endGuard(): void {
    if (this.#mouse.owner() === "guard") {
      this.#mouse.releaseHold("guard");
    }
    this.#lowerGuard();
  }

  #lowerGuard(): void {
    if (this.#guardHold.end()) {
      this.host.queue(() => guardCommand(null));
    }
    this.#updatePointerOwner();
  }

  #sendGuardLane(): void {
    const lane = this.#guardHold.pending();
    if (lane !== undefined) {
      this.host.queue(() => guardCommand(lane));
    }
  }

  /**
   * Interact (E / gamepad Start): the shared client model's one ladder (#1252), which the native client and the touch
   * button read too. It works a glyph in reach even with the weapon drawn (#1019); everything else needs free hands:
   * raid preparation (#532), quest evidence (#1019), a load (#1077), the selected NPC's quest action or talk, skinning
   * the selected corpse (#917), setting a load down, a door (#158), a seat (#619), a repair (#305), raid aid (#531), an
   * ore vein (#917), then talking to the nearest NPC in reach. The zone checks every intent.
   */
  interact(): void {
    const projection = this.host.projection;
    // The arena (#551) has none of the hosted world's doors, quests or veins.
    if (!projection || this.host.arena) { return; }
    const press = interactPress(projection, this.host.quests.state.sheet);
    switch (press.kind) {
      case "nothing":
        return;
      case "sheathe-first":
        this.host.chat.note(`${press.text}.`);
        return;
      case "command": {
        const command = press.command;
        this.host.queue(() => command);
        return;
      }
      case "loot":
        if (!this.host.loot.open) { this.host.loot.toggle(); }
        return;
      case "talk":
        this.#talkTo(press.npc, press.selected);
        return;
    }
  }

  /**
   * Talks to NPC `npc`: a selected one opens its trade or quest dialog, an unselected one is selected first and opens
   * once the zone accepts the selection, as after a click.
   */
  #talkTo(npc: number, selected: boolean): void {
    if (selected) {
      if (this.host.catalog?.vendors.has(npc)) { this.host.vendor.toggle(); } else { this.host.quests.toggleDialog(); }
      return;
    }
    const target: EntityRef = { kind: "npc", id: npc };
    this.host.queue((projection) => projection.units.find("npc", npc) >= 0
      ? { kind: "select-target", target } : null, (sequence) => {
      if (sequence !== null) {
        this.#pendingNpc = { target, sequence };
      }
    });
  }

  /**
   * The Interact prompt (#1649): what the Interact key does now, named, with `interactKey` (or the weapon toggle's
   * `sheatheKey` when a drawn weapon blocks it) in front, and the cue words of the one object it names. The shared
   * client model reads it from the same ladder `interact` presses, once per projection, quest sheet and key labels.
   */
  prompt(interactKey: string | undefined, sheatheKey: string | undefined): InteractPrompt | null {
    const projection = this.host.projection;
    const sheet = this.host.quests.state.sheet;
    const cached = this.#prompt;
    if (cached.projection !== projection || cached.sheet !== sheet || cached.interactKey !== interactKey || cached.sheatheKey !== sheatheKey) {
      const prompt = projection && !this.host.arena ? interactPrompt(projection, sheet, interactKey, sheatheKey) : null;
      this.#prompt = { projection, sheet, interactKey, sheatheKey, prompt };
    }
    return this.#prompt.prompt;
  }

  /** Which touch context buttons apply now (#434), from the last received projection and the shared Interact ladder (#1252). */
  touchContext(): TouchContext {
    const projection = this.host.projection;
    const sheet = this.host.quests.state.sheet;
    // The ladder reads a whole projection, so it runs once per projection and sheet, not every frame.
    if (this.#touchNext.projection !== projection || this.#touchNext.sheet !== sheet) {
      this.#touchNext = { projection, sheet, next: projection && !this.host.arena ? nextInteraction(projection, sheet) : null };
    }
    return touchContext(projection, {
      isVendor: (npc) => this.host.catalog?.vendors.has(npc) ?? false,
      next: this.#touchNext.next,
      arena: this.host.arena,
    });
  }

  /** The touch interact button: open the loot of a corpse in reach, otherwise the keyboard Interact. */
  touchInteract(): void {
    if (this.touchContext().interact === "loot") {
      if (!this.host.loot.open) {
        this.host.loot.toggle();
      }
      return;
    }
    this.interact();
  }

  movement({ held, jumps, rolls }: WorldInput): MovementInput {
    const input = movementInput(held, this.host.orbit.facing(), this.#movementFacing, jumps, this.#drag?.mode ?? "none",
      this.#cameraMode.kind === "focused" || this.#pointerOwner === "camera" || (this.#pointerOwner === "gesture" && this.#locked));
    this.#movementFacing = input.facing;
    return rolls === undefined ? input : { ...input, rolls };
  }

  /**
   * One mouse owner at a time (#636): the left button selects (or confirms an aim or wheel, and does
   * nothing during a strike or guard hold); the right button cancels a held gesture without firing,
   * otherwise the viewer's cast. Touch keeps its drag, pinch and tap selection.
   */
  pointerDown(event: PointerEvent): void {
    if (event.pointerType !== "touch") {
      this.#mousePress(event);
      return;
    }
    this.#powerDraw.cancel();
    // A finger supersedes mouse capture; existing touch drag/pinch stays authoritative.
    this.releasePointerLock();
    this.#updatePointerOwner();
    this.#touches.set(event.pointerId, { x: event.clientX, y: event.clientY });
    // A second finger turns the look drag into a pinch zoom; neither finger selects.
    if (this.#touches.size === 2 && this.#drag) {
      try {
        this.host.canvas.setPointerCapture(event.pointerId);
      } catch {
        // The pinch still tracks the finger while it stays over the canvas.
      }
      this.#primaryClick.reset();
      this.#pinch = this.#touchSpread();
      return;
    }
    this.#beginDrag(event, "turn");
  }

  #mousePress(event: PointerEvent): void {
    if (event.button === 2) {
      // Right click never fires: it drops a held draw (#607) and cancels the gesture or the cast.
      this.#powerDraw.cancel();
      const click = this.#mouse.rightClick();
      if (click.outcome === "cancel") {
        this.#gestureEnded(click.ended);
      } else {
        this.host.queue(cancelCast);
        // Without capture, a right drag still turns the character.
        if (this.#cameraMode.kind === "free-look" && this.#pointerOwner === "interface") { this.#beginDrag(event, "turn"); }
      }
      return;
    }
    if (event.button !== 0) {
      return;
    }
    // A click drops a held draw (#607) and is nothing else.
    if (this.#powerDraw.cancel()) { return; }
    if (this.#cameraMode.kind === "free-look" && this.#pointerOwner === "interface" && event.pointerType === "mouse"
      && !this.#mouse.gesture) {
      // A click on a unit or door under the free cursor selects it on release; any other click
      // recaptures mouse-look then, within the press's user activation (#636).
      this.#beginDrag(event, "orbit");
      this.#recaptureClick = true;
      return;
    }
    const click = this.#mouse.leftClick();
    // An armed aim throws (#649); a hold or held aim ignores the left button; a tapped-open wheel
    // runs the pointed-at sector, or nothing from the centre (#653).
    if (click.outcome === "throw" && click.ability !== null) {
      this.#throwAimed(click.ability);
      return;
    }
    if (click.outcome === "confirm") {
      if (click.action !== null) { this.onWheelAction?.(click.action); }
      this.#updatePointerOwner();
      return;
    }
    if (click.outcome !== "select") { return; }
    if (this.#pointerOwner === "camera" || this.#cameraMode.kind === "focused") {
      // Selects on the release, unless the press became mouse-look travel.
      this.#primaryClick.down(event);
      this.#lockedTravel = 0;
      return;
    }
    this.#beginDrag(event, "orbit");
  }

  #beginDrag(event: PointerEvent, mode: "orbit" | "turn"): void {
    if (this.#drag) {
      return;
    }
    try {
      this.host.canvas.setPointerCapture(event.pointerId);
    } catch {
      return;
    }
    // A finger drag looks and turns the character with the view (#434); a tap still selects.
    this.#drag = { pointerId: event.pointerId, x: event.clientX, y: event.clientY, mode };
    this.#primaryClick.down(event);
    this.host.canvas.dataset.drag = mode;
  }

  /** Requests Pointer Lock for free look; the browser may refuse, and the next world click retries. */
  recapture(): void {
    if (this.#cameraMode.kind === "free-look" && document.pointerLockElement !== this.host.canvas) {
      void this.host.canvas.requestPointerLock().catch(() => {});
    }
  }

  /** Losing focus retires the gesture without firing or selecting. */
  cancelPointer(): void {
    this.interruptGesture();
    this.#powerDraw.cancel();
    this.#endDrag();
    this.releasePointerLock();
    this.#updatePointerOwner();
  }

  /**
   * Pointer Lock is browser-owned: the presentation only requests it during user input. Losing it
   * without asking (the browser's Escape) ends a gesture without firing and opens the game menu.
   */
  pointerLockChanged(): void {
    const locked = document.pointerLockElement === this.host.canvas;
    if (this.#locked && !locked) {
      this.interruptGesture();
      this.#powerDraw.cancel();
      if (!this.#releasingLock) { this.onPointerLockLost?.(); }
    }
    this.#locked = locked;
    this.#releasingLock = false;
    // A capture an aim asked for that arrived after it ended gives a focus its cursor back (#649).
    if (locked && this.#cameraMode.kind === "focused" && !this.#mouse.gesture) { this.releasePointerLock(); }
    this.#updatePointerOwner();
  }

  releasePointerLock(): void {
    if (document.pointerLockElement === this.host.canvas) {
      this.#releasingLock = true;
      document.exitPointerLock();
    }
  }

  #updatePointerOwner(): void {
    this.#pointerOwner = pointerOwner(this.#cameraMode, document.pointerLockElement === this.host.canvas,
      this.#mouse.gesture);
    this.host.canvas.dataset.pointerOwner = this.#pointerOwner;
    this.host.canvas.dataset.mouseOwner = this.#mouse.owner();
    this.#showWheel();
  }

  pointerMove(event: PointerEvent): void {
    if (event.pointerType !== "touch" && this.#mouse.gesture) {
      // The gesture owns the motion (#636); a locked camera holds still, a free one keeps turning.
      const turn = this.#mouse.motion(event.movementX, event.movementY);
      this.#followGestureAim();
      // An open wheel (#653) lights the sector the motion points at; the camera holds still.
      if (this.#mouse.owner() === "wheel") { this.#showWheel(); }
      if (turn && (document.pointerLockElement === this.host.canvas || this.#mouse.owner() === "aim")) {
        this.host.orbit.orbit(event.movementX * this.#lookSensitivity, event.movementY * this.#lookSensitivity);
      }
      return;
    }
    if (this.#pointerOwner === "camera" && event.pointerType !== "touch") {
      this.#lockedTravel += Math.hypot(event.movementX, event.movementY);
      if (this.#lockedTravel > 6) { this.#primaryClick.reset(); }
      this.host.orbit.orbit(event.movementX * this.#lookSensitivity, event.movementY * this.#lookSensitivity);
      return;
    }
    this.#primaryClick.move(event);
    if (this.#touches.has(event.pointerId)) {
      this.#touches.set(event.pointerId, { x: event.clientX, y: event.clientY });
      if (this.#pinch !== null) {
        const spread = this.#touchSpread();
        if (spread > 0 && this.#pinch > 0) {
          this.host.orbit.zoomBy(spread / this.#pinch);
        }
        this.#pinch = spread;
        return;
      }
    }
    const drag = this.#drag;
    if (!drag || drag.pointerId !== event.pointerId) {
      return;
    }
    const sensitivity = this.#lookSensitivity;
    this.host.orbit.orbit((event.clientX - drag.x) * sensitivity, (event.clientY - drag.y) * sensitivity);
    drag.x = event.clientX;
    drag.y = event.clientY;
  }

  /** The held strike's aim display and wind-up, or the held guard's lane, follow the mouse. */
  #followGestureAim(): void {
    const aim = this.#mouse.aim();
    if (aim.strike) {
      this.host.classHud.showStrikeAim(aim.strike);
      this.#aimWindUp();
    }
    if (aim.guard) {
      this.#guardHold.aimWithPointer(aim.guard);
      this.#sendGuardLane();
    }
  }

  pointerEnd(event: PointerEvent): void {
    if (event.pointerType !== "touch" && this.#drag?.pointerId !== event.pointerId) {
      // A click that started selecting selects only if no gesture took the mouse meanwhile.
      if (this.#primaryClick.end(event) && !this.#mouse.gesture) {
        this.#selectAt(event, document.pointerLockElement === this.host.canvas);
      }
      this.#lockedTravel = 0;
      return;
    }
    if (this.#touches.delete(event.pointerId) && this.#pinch !== null) {
      // Lifting either pinch finger ends the gesture; the other finger must lift before a new drag.
      this.#pinch = null;
      if (this.host.canvas.hasPointerCapture(event.pointerId)) {
        this.host.canvas.releasePointerCapture(event.pointerId);
      }
      this.#endDrag();
      return;
    }
    if (this.#drag?.pointerId !== event.pointerId) {
      return;
    }
    // Explicit release can precede the browser's queued lostpointercapture event.
    // Inspect ownership now, before a later pointerup can turn it into a click.
    if (event.type === "pointerup" && !this.host.canvas.hasPointerCapture(event.pointerId)) {
      this.#endDrag();
      return;
    }
    // A tap, or a click that never became a drag, selects; a released free look's click on
    // nothing recaptures mouse-look.
    const recapture = this.#recaptureClick;
    this.#recaptureClick = false;
    if (this.#primaryClick.end(event) && !this.#mouse.gesture && !this.#selectAt(event, false) && recapture) {
      this.recapture();
    }
    if (this.#drag?.pointerId === event.pointerId) {
      this.#endDrag();
    }
  }

  /** Selects (or swings the door) under the pointer or crosshair; `true` if anything was picked. */
  #selectAt(event: PointerEvent, centred: boolean): boolean {
    const picked = this.host.pick(event, centred);
    this.#pendingNpc = null;
    // A click on the door leaf asks the zone to swing it; the zone checks reach (#158).
    if (picked?.kind === "door") {
      if (this.host.projection?.viewer.weaponDrawn) { this.host.requireFreeHands(); }
      this.host.queue((projection) => doorToggle(projection, picked.id));
    }
    const target = picked?.kind === "door" ? null : picked;
    if (!picked && this.#cameraMode.kind === "focused" && event.pointerType === "mouse") {
      // With Escape now the game menu (#636), a focused click on empty world clears the focus.
      this.host.queue(() => ({ kind: "select-target", target: null }));
    }
    if (target) {
      this.host.queue((projection) => projection.units.indexOf(target) >= 0
        ? { kind: "select-target", target } : null, (sequence) => {
        if (target.kind === "npc" && sequence !== null) {
          if (this.host.projection?.viewer.weaponDrawn) { this.host.requireFreeHands(); }
          else { this.#pendingNpc = { target, sequence }; }
        }
      });
    }
    return Boolean(picked);
  }

  /** The distance between the first two fingers on the canvas, in CSS pixels. */
  #touchSpread(): number {
    const [first, second] = [...this.#touches.values()];
    return first && second ? Math.hypot(first.x - second.x, first.y - second.y) : 0;
  }

  #endDrag(): void {
    this.#touches.clear();
    this.#pinch = null;
    this.#primaryClick.reset();
    this.#recaptureClick = false;
    this.#lockedTravel = 0;
    const drag = this.#drag;
    if (drag && this.host.canvas.hasPointerCapture(drag.pointerId)) {
      this.host.canvas.releasePointerCapture(drag.pointerId);
    }
    this.#drag = null;
    delete this.host.canvas.dataset.drag;
  }

  wheel(event: WheelEvent): void {
    const lines = event.deltaMode === WheelEvent.DOM_DELTA_PIXEL
      ? event.deltaY / cameraRules().pixelsPerWheelLine
      : event.deltaMode === WheelEvent.DOM_DELTA_LINE ? event.deltaY : event.deltaY * 3;
    // Scrolling up (negative delta) zooms in.
    this.host.orbit.zoom(-lines);
  }

}

/** The `use-door` that flips `door` from its latest projected state. */
function doorToggle(projection: ProjectionView, door: number): WorldCommand {
  return { kind: "use-door", door, open: !projection.doors.some((view) => view.door === door && view.open) };
}

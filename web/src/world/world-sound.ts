import type { GameAudioHandle, Vec3 } from "@moritzbrantner/game-audio";

/**
 * Combat sounds in the browser (#447): the shared `game-audio` director on Web Audio, playing the
 * CC0 `combat-sounds` bundle. The cues and fades come from the shared presenter
 * (`mmorpg_presentation::audio`, the same mapping the native client plays), so this adapter only
 * forwards them, places the listener at the camera and applies the volume preferences. The
 * package unlocks audio on the first gesture and suspends it while the page is hidden; if Web
 * Audio, the wasm or the bundle is unavailable every call is silent and the visuals are unchanged.
 */
export const SOUND_BUNDLE = `${import.meta.env.BASE_URL}sounds/combat-sounds/`;

/**
 * The presenter's sound operations since it was last asked (#447, #1084): `words` holds `[0, entity, x, y, z]` per cue
 * played (metres) and `[1, entity]` per fade, in order; `strings` the played cues' kind and key, two lines a play.
 */
export type SoundOps = { readonly words: Float64Array; readonly strings: readonly string[] };

export type AudioPreferences = { masterVolume: number; effectsVolume: number; uiVolume: number; muted: boolean };

type BundleManifest = { assets: { key: string; path: string }[] };

export class WorldSound {
  readonly #audio: GameAudioHandle;

  constructor(audio: GameAudioHandle) {
    this.#audio = audio;
  }

  /**
   * Loads the bundle's SoundManifest, lets `compose` add mmorpg's cues (the wasm
   * `soundManifest`) and opens the audio handle. Resolves to null when the bundle is missing.
   */
  static async open(compose: (bundle: string) => string, fetcher: typeof fetch = fetch): Promise<WorldSound | null> {
    try {
      const bundle = await (await fetcher(`${SOUND_BUNDLE}manifest.json`)).json() as BundleManifest;
      const entry = bundle.assets.find((asset) => asset.key === "combat-sounds.sound-manifest");
      if (!entry) { throw new Error("The combat-sounds bundle has no SoundManifest."); }
      const manifest = compose(await (await fetcher(`${SOUND_BUNDLE}${entry.path}`)).text());
      const { createGameAudio } = await import("@moritzbrantner/game-audio");
      return new WorldSound(await createGameAudio({ manifest, baseUrl: SOUND_BUNDLE }));
    } catch (error) {
      console.warn("Sound is unavailable", error);
      return null;
    }
  }

  /** Plays and fades the operations of the projections just pushed to the presenter. */
  apply({ words, strings }: SoundOps): void {
    let play = 0;
    for (let at = 0; at < words.length;) {
      if (words[at] === 0) {
        const kind = strings[play * 2]!;
        const key = strings[play * 2 + 1]!;
        this.#audio.trigger({ key, kind, entity: words[at + 1]!, position: [words[at + 2]!, words[at + 3]!, words[at + 4]!] });
        play += 1;
        at += 5;
      } else {
        this.#audio.stopEntity(words[at + 1]!);
        at += 2;
      }
    }
  }

  /** A new connection: every voice fades; cue keys already heard stay silent. */
  reset(): void {
    this.#audio.reset();
  }

  /** The listener at the camera eye, with its right ear along the camera's right axis. */
  listen(eye: Vec3, right: Vec3): void {
    this.#audio.setListener(eye, right);
  }

  /** The catalog's audio settings through game-audio's settings mapping (percent volumes). */
  setPreferences(preferences: AudioPreferences): void {
    this.#audio.applySetting("audio.master_volume", preferences.masterVolume, true);
    this.#audio.applySetting("audio.effects_volume", preferences.effectsVolume, true);
    this.#audio.applySetting("audio.ui_volume", preferences.uiVolume, true);
    this.#audio.applySetting("audio.muted", preferences.muted);
  }

  /** Once per frame, so finished voices free their slots. */
  pump(): void {
    this.#audio.pump();
  }
}

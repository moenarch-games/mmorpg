import { wasm } from "../wasm";
import type { AccountSignIn } from "../session/account-signin";
import { decodeWelcome } from "../session/frames";
import type { ControlReply } from "../session/control-wire";
import { webTransportConnector } from "../session/webtransport";
import type { ZoneServer } from "./online-config";
import { classChoiceCodes, type JoinCharacter } from "./world-source";

const KEY = "mmorpg.account-characters.v1";
type Control = (request: Uint8Array) => Promise<ControlReply>;

export function hasAccountCharacter(storage: Storage, slot: string): boolean {
  const raw = storage.getItem(KEY);
  return raw !== null && Object.hasOwn(JSON.parse(raw), slot);
}

/** Leave the roster-only session before waiting for a human; leases start on the later claim. */
export async function selectAccountCharacter(account: AccountSignIn, server: ZoneServer, character: JoinCharacter, signal: AbortSignal): Promise<Pick<JoinCharacter, "accountCharacter" | "classId" | "sex">> {
  signal.throwIfAborted();
  const conn = webTransportConnector(server.certificateHash)(server.route.url, () => {});
  const { classId, sex } = classChoiceCodes(character);
  const appearance = 1 + classId * 2 + sex;
  const list = async () => {
    decodeWelcome(await conn.welcome);
    signal.throwIfAborted();
    if (!conn.control) throw new Error("The world has no account service.");
    const capability = await conn.control(new Uint8Array([1, 0]));
    signal.throwIfAborted();
    if (!capability.accepted || capability.payload.length !== 2 || capability.payload[0] !== 1 || capability.payload[1] !== 5) {
      throw new Error("The configured world did not offer account admission.");
    }
    const response = await conn.control(wasm.accountAuthentication(account.token(server.route)));
    signal.throwIfAborted();
    if (!response.accepted) {
      account.forget();
      throw new Error("The world refused account sign-in. Enter again to sign in.");
    }
    const raw = localStorage.getItem(KEY) ?? "{}";
    if (raw.length > 131_072) throw new Error("The account character file is too large.");
    return wasm.accountRoster(response.payload, raw, character.id, appearance);
  };
  let timer: ReturnType<typeof setTimeout> | undefined;
  let cancelList = () => {};
  const cancelled = new Promise<never>((_, reject) => {
    cancelList = () => reject(signal.reason);
    signal.addEventListener("abort", cancelList, { once: true });
    timer = setTimeout(() => reject(new Error("The account roster request timed out.")), 10_000);
  });
  const roster = await Promise.race([list(), cancelled]).finally(() => {
    signal.removeEventListener("abort", cancelList);
    clearTimeout(timer);
    conn.close();
  });
  signal.throwIfAborted();

  const dialog = document.createElement("dialog");
  dialog.setAttribute("aria-label", "Account characters");
  const heading = document.createElement("h2");
  heading.textContent = "Account characters";
  const note = document.createElement("p");
  note.textContent = "Choose a saved character, or create one with the local slot’s class and body.";
  dialog.append(heading, note);
  function button(label: string, value: string, disabled = false) {
    const row = document.createElement("p");
    const action = document.createElement("button");
    action.textContent = label;
    action.disabled = disabled;
    action.autofocus = value === roster.suggested;
    action.onclick = () => dialog.close(value);
    row.append(action);
    dialog.append(row);
  }
  for (const entry of roster.entries) button(entry.label, entry.id);
  button(`Create ${character.sex} ${character.classId}`, "create", roster.full);
  button("Cancel", "");
  document.body.append(dialog);
  const cancel = () => dialog.close();
  try {
    await new Promise<void>((resolve) => {
      dialog.onclose = () => resolve();
      dialog.showModal();
      signal.addEventListener("abort", cancel, { once: true });
    });
    signal.throwIfAborted();
    if (!dialog.returnValue) throw new Error("Character selection cancelled.");
    const picked = roster.entries.find(entry => entry.id === dialog.returnValue);
    if (picked) return { accountCharacter: picked.id, classId: picked.class, sex: picked.sex };
    return { accountCharacter: null, classId: character.classId, sex: character.sex };
  } finally {
    signal.removeEventListener("abort", cancel);
    dialog.remove();
  }
}

export async function accountCharacter(control: Control, character: JoinCharacter, appearance: number): Promise<string> {
  let id = character.accountCharacter;
  if (id === undefined) throw new Error("Choose an account character before entering the world.");
  if (id === null) {
    const created = await control(wasm.accountCreate(appearance));
    if (!created.accepted) throw new Error("The world could not create the account character.");
    id = wasm.accountCreated(created.payload);
  }
  const selected = id;
  await navigator.locks.request(KEY, () => {
    const slots: Record<string, string[]> = JSON.parse(localStorage.getItem(KEY) ?? "{}");
    const known = slots[character.id] ?? [];
    slots[character.id] = [...known.filter(entry => entry !== selected), selected];
    localStorage.setItem(KEY, JSON.stringify(slots));
  });
  return id;
}

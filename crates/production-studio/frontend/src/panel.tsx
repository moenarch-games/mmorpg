// Collapsible review sections (#1592): a heading's own button opens and closes the section, and
// the reviewer's choice is remembered in this browser. Some sections start closed on a phone so
// the viewer and the decision stay near the top; every section starts open on a wide screen.
import { useEffect, useId, useState, type ReactNode } from "react";

/** Phone and narrow tablet layout; the same breakpoint as `studio.css`. */
export const SMALL_SCREEN = "(max-width: 800px)";
const STORAGE_KEY = "production-studio.panels";

/** `true` or `false`: start so everywhere; `"wide"`: open on a wide screen, closed on a small one. */
export type DefaultOpen = boolean | "wide";

export function smallScreen(): boolean {
  return typeof matchMedia === "function" && matchMedia(SMALL_SCREEN).matches;
}

/** The remembered state wins over the default; the default depends on the screen. */
export function initialOpen(remembered: boolean | undefined, defaultOpen: DefaultOpen, small: boolean): boolean {
  if (remembered !== undefined) { return remembered; }
  return defaultOpen === "wide" ? !small : defaultOpen;
}

function rememberedStates(): Record<string, boolean> {
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? "{}");
    return parsed && typeof parsed === "object" ? parsed as Record<string, boolean> : {};
  } catch { return {}; }
}

function remember(id: string, open: boolean) {
  try { localStorage.setItem(STORAGE_KEY, JSON.stringify({ ...rememberedStates(), [id]: open })); } catch { /* private mode: not remembered */ }
}

/** A section's open state, remembered under `id`, opened (without remembering) while `force` holds. */
export function usePanel(id: string, defaultOpen: DefaultOpen, force = false): [boolean, () => void] {
  const [open, setOpen] = useState(() => initialOpen(rememberedStates()[id], defaultOpen, smallScreen()));
  useEffect(() => { if (force) { setOpen(true); } }, [force]);
  const toggle = () => setOpen((now) => { remember(id, !now); return !now; });
  return [open, toggle];
}

type Props = {
  /** Remembered under this key; the same for every task, so a closed section stays closed. */
  id: string;
  title: ReactNode;
  /** Shown beside the title even when closed, e.g. "all 7 pass". */
  aside?: ReactNode;
  defaultOpen?: DefaultOpen;
  force?: boolean;
  className?: string;
  children: ReactNode;
};

function Toggle({ open, body, onToggle, children }: { open: boolean; body: string; onToggle: () => void; children: ReactNode }) {
  return <button type="button" className="panel-toggle" aria-expanded={open} aria-controls={body} onClick={onToggle}>{children}</button>;
}

/** A section with a heading (`h3`, or `h4` inside the viewer). */
export function Panel({ id, title, aside, defaultOpen = true, force, className, children, level = 3 }: Props & { level?: 3 | 4 }) {
  const [open, toggle] = usePanel(id, defaultOpen, force);
  const heading = useId();
  const body = useId();
  const Heading = level === 3 ? "h3" : "h4";
  return (
    <section className={`panel${className ? ` ${className}` : ""}`} aria-labelledby={heading} data-panel={id} data-open={open}>
      <Heading id={heading} className="panel-head">
        <Toggle open={open} body={body} onToggle={toggle}>{title}</Toggle>
        {aside && <span className="small panel-aside"> {aside}</span>}
      </Heading>
      <div id={body} hidden={!open}>{children}</div>
    </section>
  );
}

/** A group of viewer controls: a fieldset whose legend opens and closes it. */
export function FieldPanel({ id, title, aside, defaultOpen = true, force, className, children }: Props) {
  const [open, toggle] = usePanel(id, defaultOpen, force);
  const body = useId();
  return (
    <fieldset className={`panel${className ? ` ${className}` : ""}`} data-panel={id} data-open={open}>
      <legend><Toggle open={open} body={body} onToggle={toggle}>{title}</Toggle>{aside && <span className="small panel-aside"> {aside}</span>}</legend>
      <div id={body} hidden={!open}>{children}</div>
    </fieldset>
  );
}

import { incident } from '../utils/incidents';
import { useEffect, useRef, useState } from 'react';
import { ConfirmDialog, Menu } from '@lambda-house/ui';
import { Terminal, type IDecoration, type IMarker } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import { Unicode11Addon } from '@xterm/addon-unicode11';
import '@xterm/xterm/css/xterm.css';
import { harnessApi, pastedImage, pointerMatcher, pointerSpans, SESSION_DRAG_TYPE, shellQuote, textSpans, type NeedLinks, type PointerMatcher, type TerminalCell } from '../utils/harness';
import { isPaletteKey } from '../utils/platform';
import { excerptFromSelection } from '../utils/taskCopy';
import { openExternal } from '../utils/tauri';
import { webLinks, webTarget, type ReferenceMatcher, type WebTarget } from '../utils/terminalLinks';
import { isCopyKey, isNewLineKey, isTaskKey, terminalTask, type TerminalTask } from '../utils/terminalTask';
import TaskCopyDialog, { type AskSetup } from './TaskCopyDialog';
import { MAX_KEPT, TerminalKeep } from '../utils/terminalKeep';
import { disableOutputScrollbarReveal, tryWebgl } from '../utils/terminalRenderer';
import { isBannerRefusal, isHeldRefusal, madeByTerminal, useBannerHold } from '../utils/bannerHold';
import { attachCounts, type AttachCounter } from '../utils/attachCount';
import { TERMINAL_FONT_FALLBACK, terminalFontFamily, useTerminalFont, whenFontLoads, type TerminalFont } from '../utils/terminalFont';

/** How long the pane's size must stay the same before the terminal is fitted to it. */
export const RESIZE_SETTLE_MS = 200;
/**
 * A session that ends this soon after a key press in its terminal was quit by
 * the person (Ctrl-D twice, /exit): it leaves the list like a closed one. One
 * that ends on its own stays, with its output, until it is removed.
 */
export const QUIT_WINDOW_MS = 10_000;

const err = (e: unknown) => e instanceof Error ? e.message : String(e);
const INPUT_DROPPED_NOTICE = 'Terminal input was dropped. Check the prompt and retype the lost keys.';
// An Enter that ends lost keys is not sent: said, or the operator reads "Enter does nothing" (MCR-354)
const ENTER_DROPPED_NOTICE = 'Keys were dropped, so that Enter was not sent. Check the prompt, then press Enter again.';
const DROPPED_NOTICES = new Set([INPUT_DROPPED_NOTICE, ENTER_DROPPED_NOTICE]);

/** Colours from the shared tokens (@lambda-house/tokens), light or dark. */
function theme(element: HTMLElement) {
  const css = getComputedStyle(element);
  const v = (name: string, fallback: string) => css.getPropertyValue(name).trim() || fallback;
  return {
    background: v('--canvas', '#1e1e1e'),
    foreground: v('--text', '#cccccc'),
    cursor: v('--accent', '#4fc1ff'),
    selectionBackground: v('--selected', '#094771'),
  };
}

function applyFont(t: Terminal, { family, size }: TerminalFont) {
  t.options.fontFamily = terminalFontFamily(family);
  t.options.fontSize = size;
}

/** Terminals that were not mounted when their web font finished loading: measured again when shown. */
const unmeasured = new WeakSet<Terminal>();

/** The current font set again by way of the fallback: xterm measures cells only when an option changes. */
function remeasure(t: Terminal) {
  t.options.fontFamily = TERMINAL_FONT_FALLBACK;
  applyFont(t, useTerminalFont.getState());
}

/** Hidden terminals kept with what they showed (MCR-139); see utils/terminalKeep.ts */
export const keep = new TerminalKeep<{ term: Terminal; fit: FitAddon }>(MAX_KEPT, ({ term }) => term.dispose());

type ViewReceiver = {
  start: (from: number | null) => void;
  data: (bytes: Uint8Array) => void;
  ready: () => void;
  error: (error: unknown) => void;
};

/** The runner view can outlive the terminal that first asked for it. */
class TerminalView {
  handle: number | null = null;
  private receiver?: ViewReceiver;
  private from?: number | null;
  private queued: Uint8Array[] = [];
  private closed = false;
  /** The session whose count this view holds in `attachCounts` (MCR-155) */
  private counted: string | null = null;
  /** This view's attach count, ended when the view closes (review 18379) */
  private counter: AttachCounter | null = null;

  listen(receiver: ViewReceiver) {
    this.receiver = receiver;
    if (this.from !== undefined) receiver.start(this.from);
    if (this.receiver !== receiver) return;
    if (this.handle !== null) receiver.ready();
    const queued = this.queued;
    this.queued = [];
    for (const bytes of queued) receiver.data(bytes);
  }

  pause() { this.receiver = undefined; }

  open(id: string, since: number | null) {
    // What this attach got, for the Usage pane (MCR-155): numbers only, shown once the runner answered
    const counter = attachCounts.begin(since);
    this.counter = counter;
    this.counted = id;
    attachCounts.hold(id);
    void harnessApi.attach(id, since, {
      start: (from, replay) => {
        if (this.closed) return;
        if (counter.start(from, replay ?? null, performance.now())) attachCounts.publish(id, counter);
        this.from = from;
        this.receiver?.start(from);
      },
      data: bytes => {
        if (this.closed) return;
        // An empty frame is the stream's end: it ends a replay still arriving
        if (counter.data(bytes.length, performance.now())) attachCounts.changed();
        if (this.receiver) this.receiver.data(bytes);
        else this.queued.push(bytes);
      },
    }).then(handle => {
      if (this.closed) { void harnessApi.detach(handle); return; }
      this.handle = handle;
      this.receiver?.ready();
    }).catch(error => this.receiver?.error(error));
  }

  dispose() {
    if (this.closed) return;
    this.closed = true;
    // A replay still arriving stops here: its count says so, with the bytes that came
    if (this.counter?.end('closed')) attachCounts.changed();
    this.counter = null;
    if (this.counted !== null) attachCounts.release(this.counted);
    this.counted = null;
    this.pause();
    this.queued = [];
    if (this.handle !== null) void harnessApi.detach(this.handle);
  }
}

/**
 * One hosted terminal. Mounting attaches a view (the runner replays its
 * scrollback, then streams); unmounting detaches. The agent keeps running.
 *
 * Paste (docs/AGENT_HARNESS_DESIGN.md, "Clipboard"): Cmd-V text goes through
 * xterm's bracketed paste, so a multi-line paste never submits early. An image
 * with no text is saved and its path typed. Ctrl-V reaches the agent as ^V
 * (Claude Code reads the clipboard image itself).
 */
export default function TerminalPane({ id, name, active, focusOnMount = false, onQuit, isSession, onSession, onEnded, needs, onNeed, references, focusAt, onFocused, newLineOnShiftEnter = false, ask }: {
  id: string; active: boolean;
  /** An agent chat: Shift+Enter types a new line (LF) instead of sending the line */
  newLineOnShiftEnter?: boolean;
  /** The selected pane may take the keyboard when it mounts. */
  focusOnMount?: boolean;
  /** An agent's session: its selection may be asked about in a session of its own (MCR-125 S1) */
  ask?: AskSetup;
  /** Its name in the Live list, for the Copy as task dialog (MCR-125) */
  name?: string;
  /** The session ended right after the person pressed keys in it: they quit the agent themselves */
  onQuit?: () => void;
  /** Whether an id is a session the app can show: `mcr:<id>` in the output is then a link */
  isSession?: (id: string) => boolean;
  /** A click on such a link */
  onSession?: (id: string) => void;
  /** A click on `mcr:<id>` of a session that ended (MCR-403) */
  onEnded?: (id: string) => void;
  /** The open needs: `need:<part>/<id>`, and a bare id of this session's own, are then links (MCR-219) */
  needs?: NeedLinks;
  /** A click on a need link, with its part and id. It opens the need's card and answers nothing */
  onNeed?: (part: string, id: string) => void;
  /** The references of this session's folder (MCR-455): a ticket key, a request number or a commit hash the person's setting names is then a link to its address */
  references?: ReferenceMatcher | null;
  /** Changes when this terminal is to take the keyboard, as after a click on a link to its session */
  focusAt?: number;
  /** It took the keyboard for `focusAt`: the request is served and must not be handed to a later mount */
  onFocused?: () => void;
}) {
  const quit = useRef(onQuit);
  quit.current = onQuit;
  const sessions = useRef({ isSession, onSession, onEnded, needs, onNeed, onFocused, references });
  sessions.current = { isSession, onSession, onEnded, needs, onNeed, onFocused, references };
  // What is a link now: sessions that run, needs that are open
  const matcher = (): PointerMatcher | null => {
    const { isSession: known, needs: open } = sessions.current;
    return known || open ? pointerMatcher(known, open) : null;
  };
  // Looks at the pointers on screen again (MCR-106)
  const pointers = useRef<() => void>(() => {});
  const host = useRef<HTMLDivElement>(null);
  const term = useRef<Terminal | null>(null);
  const fit = useRef<FitAddon | null>(null);
  const resend = useRef<() => void>(() => {});
  const refitSoon = useRef<() => void>(() => {});
  // A web font set before it loaded (the app's own JetBrains Mono) left xterm with the fallback's cells
  const measureOnLoad = (t: Terminal, font: TerminalFont) => whenFontLoads(font.family, font.size, () => {
    // Kept, it is measured when shown, whatever the setting is then: it may come back to this font
    if (term.current !== t) unmeasured.add(t);
    else if (useTerminalFont.getState().family === font.family) { remeasure(t); refitSoon.current(); }
  });
  const [ended, setEnded] = useState(false);
  // A kept terminal the runner could not go on with is let go, and the pane mounts a new one (review 17088)
  const [fresh, setFresh] = useState(0);
  const replacement = useRef<{ id: string; view: TerminalView } | null>(null);
  // The terminal let go had the keyboard: the new one takes it (review 17090)
  const refocus = useRef(false);
  const pendingEnter = useRef<{ id: string; retry: boolean } | null>(null);
  // Keep track across a view replacement: the next Enter may belong to lost keys.
  const inputLost = useRef(false);
  const [notice, setNotice] = useState('');
  // Copy as task (MCR-125 v0): the right-click menu on a selection, and the dialog with its passage
  const [menu, setMenu] = useState<{ x: number; y: number; text: string } | null>(null);
  const [task, setTask] = useState<string | null>(null);
  /** The dialog asks (MCR-125 S1) when it may, unless it was opened as Copy as task */
  const [asking, setAsking] = useState(true);
  const say = (text: string) => { setNotice(text); setTimeout(() => setNotice(n => n === text ? '' : n), 4000); };
  const openTask = (selection: string, toAsk = true) => {
    setMenu(null);
    const excerpt = excerptFromSelection(selection);
    setAsking(toAsk);
    if (excerpt.trim()) setTask(excerpt);
    else say('Nothing to copy as a task: the selection holds only the frame the agent draws.');
  };
  const opener = useRef(openTask);
  opener.current = openTask;
  // An http(s) address in the output opens in the browser. One that may not go
  // where it looks (utils/terminalLinks.ts) is asked about first
  const [link, setLink] = useState<WebTarget | null>(null);
  const browse = (href: string) => { openExternal(href).catch(e => say(incident('terminal.connection.failed', err(e), id))); };
  const openWeb = (url: string, shown?: string) => {
    const target = webTarget(url, shown);
    if (!target) return;
    if (target.why) setLink(target);
    else browse(target.href);
  };
  const web = useRef(openWeb);
  web.current = openWeb;
  // Only a terminal that is shown answers the app's command: never one left behind in another pane
  const shown = useRef(active);
  shown.current = active;
  // The key handler is set once per terminal; it reads the current answer
  const newLine = useRef(newLineOnShiftEnter);
  newLine.current = newLineOnShiftEnter;
  const takeFocus = useRef(focusOnMount);
  takeFocus.current = focusOnMount;
  const copyText = (text: string) => { harnessApi.copyText(text).catch(e => setNotice(incident('terminal.connection.failed', err(e), id))); };

  useEffect(() => () => {
    if (pendingEnter.current?.id === id) pendingEnter.current = null;
    inputLost.current = false;
    if (replacement.current?.id === id) {
      replacement.current.view.dispose();
      replacement.current = null;
    }
  }, [id]);

  useEffect(() => {
    const element = host.current;
    if (!element) return;
    // A session shown a moment ago comes back with the terminal it had: every
    // line it showed, and only what it missed from the runner (MCR-139)
    const kept = keep.take(id);
    let t: Terminal, f: FitAddon;
    if (kept) {
      ({ term: t, fit: f } = kept.term);
      if (t.element) element.appendChild(t.element);
      // Made before the font setting last changed, it takes the current one before it is fitted
      const font = useTerminalFont.getState();
      if (unmeasured.delete(t)) remeasure(t); else applyFont(t, font);
      measureOnLoad(t, font);
    } else {
      const font = useTerminalFont.getState();
      t = new Terminal({
        allowProposedApi: true,
        cursorBlink: true,
        fontFamily: terminalFontFamily(font.family),
        fontSize: font.size,
        scrollback: 10000,
        macOptionIsMeta: true,
        theme: theme(element),
      });
      f = new FitAddon();
      t.loadAddon(f);
      t.loadAddon(new Unicode11Addon());
      t.unicode.activeVersion = '11';
      t.open(element);
      disableOutputScrollbarReveal(t);
      measureOnLoad(t, font);
    }
    if (refocus.current) {
      refocus.current = false;
      requestAnimationFrame(() => {
        const focused = document.activeElement;
        if (shown.current && !element.closest('[inert]') && !document.hidden && term.current === t && (!focused || focused === document.body || !focused.isConnected)) t.focus();
      });
    }
    // The command panel's key is the app's: xterm would send Ctrl+Shift+P to the agent as Ctrl+P.
    // So is Copy as task's (MCR-125): Ctrl+Shift+C would reach the agent as Ctrl+C and stop its turn
    // On Windows and Linux Ctrl+Shift+C copies the selection, as in other terminals, and is never the agent's
    t.attachCustomKeyEventHandler(e => {
      if (isPaletteKey(e) || isTaskKey(e)) return false;
      // Shift+Enter in an agent chat: a new line, typed once on keydown; none of its events reach xterm
      if (newLine.current && isNewLineKey(e)) {
        if (e.type === 'keydown') t.input('\n', true);
        return false;
      }
      if (isCopyKey(e)) {
        if (e.type === 'keydown' && t.hasSelection()) copyText(t.getSelection());
        return false;
      }
      return true;
    });
    // While a banner's hold stands (MCR-180), a wheel that xterm would turn into keys (a full-screen
    // program on the alternate screen: less, man) or into a mouse report goes nowhere; scrolling the
    // scrollback sends nothing and goes on. The app refuses such keys anyway (banner.rs): this is so
    // the wheel does not seem to type. Set at every mount, because a kept terminal outlives its pane
    t.attachCustomWheelEventHandler(() => !(useBannerHold.getState().held && (t.buffer.active.type === 'alternate' || t.modes.mouseTrackingMode !== 'none')));
    // The terminal that last had the keyboard answers the app's Copy as task command, while it is shown
    const mine: TerminalTask = { hasSelection: () => shown.current && !element.closest('[inert]') && t.hasSelection() && !!t.getSelection().trim(), open: () => opener.current(t.getSelection()) };
    const claim = () => { terminalTask.current = mine; };
    t.textarea?.addEventListener('focus', claim);
    term.current = t; fit.current = f;
    // A session pointer in the output is a link to that session (MCR-82), a
    // need pointer to that need's card in the cockpit (MCR-219). A line the
    // terminal wrapped is read whole, so a pointer cut by the wrap is one link
    const buffer = () => t.buffer.active;
    const cellsOf = (y: number): TerminalCell[] => {
      const line = buffer().getLine(y);
      const cells: TerminalCell[] = [];
      for (let x = 0; line && x < line.length; x++) {
        const cell = line.getCell(x);
        cells.push({ chars: cell?.getChars() ?? '', width: cell?.getWidth() ?? 1 });
      }
      return cells;
    };
    // The rows of the line that row `y` (0-based, in the buffer) belongs to
    const lineAt = (y: number, holds: (text: string) => boolean) => {
      let first = y;
      while (first > 0 && buffer().getLine(first)?.isWrapped) first--;
      let last = y;
      while (buffer().getLine(last + 1)?.isWrapped) last++;
      // Most lines hold no link: their text, asked of xterm as one string,
      // says so without reading them cell by cell (a cell is an object each time)
      let text = '';
      for (let row = first; row <= last; row++) text += buffer().getLine(row)?.translateToString(false) ?? '';
      const rows: TerminalCell[][] = [];
      if (holds(text)) for (let row = first; row <= last; row++) rows.push(cellsOf(row));
      return { first, last, rows };
    };
    // A click, not the end of a drag that selected text inside the address, and not the right button's menu
    const clicked = (e: MouseEvent) => !e.button && !t.hasSelection();
    // An OSC 8 hyperlink: the address is not on screen, so the text that is shown is compared with it.
    // Set at every mount, because a kept terminal outlives the pane that made it
    t.options.linkHandler = {
      activate: (e, uri, range) => {
        if (!clicked(e)) return;
        web.current(uri, buffer().getLine(range.start.y - 1)?.translateToString(false, range.start.x - 1, range.end.x) ?? '');
      },
    };
    const links = t.registerLinkProvider({
      provideLinks(y, done) {
        if (!buffer().getLine(y - 1)) return done(undefined);
        const known = matcher();
        const referred = sessions.current.references;
        const { first, rows } = lineAt(y - 1, text => !!known?.(text).length || webLinks(text).length > 0 || !!referred?.(text).length);
        const pointed = known ? textSpans(rows, known) : [];
        const addressed = textSpans(rows, webLinks);
        // A reference inside a pointer or an address is part of it (`need:lead/MCR-1`, a ticket's own address)
        const taken = [...pointed, ...addressed];
        const found = [
          ...pointed.map(p => ({
            cells: p.cells, text: p.text,
            // What an ended pointer means, under the mouse (MCR-403)
            title: p.kind === 'ended' ? `Session ${p.id} has ended, or is not one of this Mac's. Click to look for it in Past.` : undefined,
            activate: () => {
              if (p.kind === 'session') return sessions.current.onSession?.(p.id);
              if (p.kind === 'ended') return sessions.current.onEnded?.(p.id);
              const at = p.id.indexOf('/');
              sessions.current.onNeed?.(p.id.slice(0, at), p.id.slice(at + 1));
            },
          })),
          // A web address opens in the browser
          ...addressed.map(w => ({ cells: w.cells, text: w.url, title: undefined as string | undefined, activate: (e: MouseEvent) => { if (clicked(e)) web.current(w.url); } })),
          // A reference opens the address the person's setting gives it (MCR-455), shown under the mouse
          ...(referred ? textSpans(rows, referred) : []).filter(r => !taken.some(t => t.start < r.end && r.start < t.end))
            .map(r => ({ cells: r.cells, text: r.text, title: `Open ${r.url}` as string | undefined, activate: (e: MouseEvent) => { if (clicked(e)) web.current(r.url); } })),
        ]
          .filter(l => l.cells.some(c => first + c.row === y - 1))
          .map(l => {
            const start = l.cells[0], end = l.cells[l.cells.length - 1];
            return {
              // Columns and rows are 1-based; the end is the link's last cell
              range: { start: { x: start.x + 1, y: first + start.row + 1 }, end: { x: end.x + end.width, y: first + end.row + 1 } },
              text: l.text,
              activate: l.activate,
              ...(l.title ? {
                hover: () => { if (host.current) host.current.title = l.title ?? ''; },
                leave: () => { if (host.current) host.current.title = ''; },
              } : {}),
            };
          });
        done(found.length ? found : undefined);
      },
    });
    // xterm underlines a link only under the mouse. So that a pointer is seen
    // to be one (MCR-106), each is underlined all the time by a decoration:
    // an element over its cells that takes no pointer events and holds no
    // text, so the cells, the selection, what is copied and the click are
    // xterm's as before. The rows that are drawn are looked at again on every
    // render, so a line rewritten in place or a session that ended loses it.
    type Mark = { marker: IMarker; decoration: IDecoration; x: number; width: number; id: string; ended: boolean };
    let marks: Mark[] = [];
    const unmark = (m: Mark) => { marks = marks.filter(other => other !== m); m.decoration.dispose(); m.marker.dispose(); };
    const mark = (row: number, x: number, width: number, id: string, ended: boolean) => {
      const marker = t.registerMarker(row - (buffer().baseY + buffer().cursorY));
      if (!marker) return;
      const decoration = t.registerDecoration({ marker, x, width, layer: 'top' });
      if (!decoration) { marker.dispose(); return; }
      decoration.onRender(element => element.classList.add('hs-pointer', ...(ended ? ['hs-pointer-ended'] : [])));
      const m = { marker, decoration, x, width, id, ended };
      marks.push(m);
      // The row left the scrollback
      marker.onDispose(() => { if (marks.includes(m)) unmark(m); });
    };
    const remark = (start: number, end: number) => {
      // xterm draws no decoration while the other screen buffer is active (a
      // full-screen program): marks made there would not be seen. The link and
      // its underline under the mouse work there all the same
      if (buffer().type === 'alternate') return;
      const known = matcher();
      const looked = new Set<number>();
      for (let row = start; row <= end; row++) {
        const y = buffer().viewportY + row;
        if (looked.has(y) || !buffer().getLine(y)) continue;
        const { first, last, rows } = lineAt(y, text => !!known?.(text).length);
        for (let r = first; r <= last; r++) looked.add(r);
        const want = known ? pointerSpans(rows, known).flatMap(p => p.cells.map(c => ({ row: first + c.row, x: c.x, width: c.width, id: p.id, ended: p.kind === 'ended' }))) : [];
        const same = (m: Mark, w: (typeof want)[number]) => m.marker.line === w.row && m.x === w.x && m.width === w.width && m.id === w.id && m.ended === w.ended;
        const have = marks.filter(m => m.marker.line >= first && m.marker.line <= last);
        have.filter(m => !want.some(w => same(m, w))).forEach(unmark);
        want.filter(w => !have.some(m => same(m, w))).forEach(w => mark(w.row, w.x, w.width, w.id, w.ended));
      }
    };
    const rendered = t.onRender(({ start, end }) => remark(start, end));
    // Marks belong to the buffer they were made in: the other one starts clean
    const switched = t.buffer.onBufferChange(() => { [...marks].forEach(unmark); remark(0, t.rows - 1); });
    // A new width rewraps the lines and moves their cells, also in the
    // scrollback: every mark is dropped, the rows in view are marked again at
    // once, and the others when they are drawn
    const reflowed = t.onResize(() => { [...marks].forEach(unmark); remark(0, t.rows - 1); });
    // The marks are drawn over the cells, so looking again needs no repaint
    pointers.current = () => remark(0, t.rows - 1);
    try { f.fit(); } catch { /* not laid out yet */ }

    const transferred = replacement.current?.id === id ? replacement.current.view : null;
    if (transferred) replacement.current = null;
    const view = transferred ?? new TerminalView();
    let disposed = false;
    // The agent must end up with the size the screen has. Sizes are sent one
    // at a time, newest last: two requests in flight can arrive in the wrong
    // order, and an agent that draws for another width than the screen's
    // garbles every repaint until the next resize.
    let wanted: { cols: number; rows: number } | null = null;
    let sending = false;
    const sendSize = async (cols: number, rows: number) => {
      wanted = { cols, rows };
      if (sending) return;
      sending = true;
      try {
        const take = () => { const next = wanted; wanted = null; return next; };
        for (let next = take(); next && !disposed; next = take()) {
          await harnessApi.resize(id, next.cols, next.rows).catch(() => {});
        }
      } finally { sending = false; }
    };
    resend.current = () => { void sendSize(t.cols, t.rows); };
    // Key presses only: xterm's own replies to the agent's queries are not the person
    let lastKey = 0;
    // What the last key press sent: xterm hands it on as data at once, after this
    let keyData: string | null = null;
    const keyed = t.onKey(({ key }) => { lastKey = Date.now(); keyData = key; });
    // Where the terminal is in the session's output: the offset of the next byte it has not seen
    let offset: number | null = kept?.offset ?? null;
    // This terminal is not to be kept or used again: the runner could not go on where it left off
    let discard = false;
    let reconnecting = false;
    let writingInput = false;
    const inputQueue: { handle: number; data: string; retry: boolean; made: boolean }[] = [];
    const loseInput = () => {
      inputLost.current = true;
      pendingEnter.current = null;
    };
    const dropInput = (data: string) => {
      if (data === '\r') {
        // This Enter belonged to the lost keys. The next one can submit again.
        inputLost.current = false;
        setNotice(incident('terminal.enter.dropped', ENTER_DROPPED_NOTICE, id));
      } else {
        loseInput();
        setNotice(incident('terminal.input.dropped', INPUT_DROPPED_NOTICE, id));
      }
    };
    const flushInput = async () => {
      if (writingInput) return;
      writingInput = true;
      try {
        // Process even dropped input in order so its Enter ends the sequence.
        for (let next = inputQueue.shift(); next && !disposed; next = inputQueue.shift()) {
          const { handle, data, retry, made } = next;
          const enter = data === '\r';
          if (discard || reconnecting || (enter && inputLost.current)) {
            dropInput(data);
            continue;
          }
          try {
            await harnessApi.input(handle, data);
            if (enter && !disposed) setNotice(n => DROPPED_NOTICES.has(n) ? '' : n);
          } catch (error) {
            if (disposed) return;
            // A focus or mouse report the app held back for a banner (MCR-180), or a reply or report the
            // terminal made that met the hold: nobody typed it, so no notice and no Enter dropped for it
            if (isHeldRefusal(error) || (made && isBannerRefusal(error))) continue;
            const message = err(error);
            if (!enter) loseInput();
            if (!discard && retry && message.startsWith('The terminal is detached') && shown.current) {
              reconnecting = true;
              refocus.current = !!document.activeElement && !!t.element?.contains(document.activeElement);
              if (enter) {
                pendingEnter.current = { id, retry: false };
                continue;
              }
            }
            setNotice(incident('terminal.input.failed', message, id));
          }
        }
      } finally {
        writingInput = false;
        if (!disposed && (discard || reconnecting)) setFresh(n => n + 1);
      }
    };
    const sendInput = (handle: number, data: string, retry: boolean, made = false) => {
      inputQueue.push({ handle, data, retry, made });
      void flushInput();
    };
    view.listen({
      start: from => {
        // The runner could not start where this terminal left off (it holds no
        // more, or it is a runner that does not say). The terminal is not reset
        // and reused: a reset leaves xterm's parser inside any sequence the last
        // bytes left unfinished, and the replay's first bytes were read as its
        // end ("ew line", review 17088). Pass this view and its replay to a new
        // terminal, including any frames that arrive before React replaces it.
        if (kept && (from === null || from !== kept.offset)) {
          discard = true;
          refocus.current = !!document.activeElement && !!t.element?.contains(document.activeElement);
          view.pause();
          replacement.current = { id, view };
          // Account for the in-flight write before dropping the queued keys.
          if (!writingInput) setFresh(n => n + 1);
          return;
        }
        offset = from;
      },
      data: bytes => {
        if (disposed || discard) return;
        if (bytes.length === 0) {
          setEnded(true);
          if (Date.now() - lastKey < QUIT_WINDOW_MS) quit.current?.();
          return;
        }
        t.write(bytes);
        if (offset !== null) offset += bytes.length;
      },
      ready: () => {
        const enter = pendingEnter.current;
        if (enter?.id === id && view.handle !== null) {
          pendingEnter.current = null;
          if (shown.current) sendInput(view.handle, '\r', enter.retry);
        }
        void sendSize(t.cols, t.rows);
      },
      error: e => {
        if (pendingEnter.current?.id === id) pendingEnter.current = null;
        setNotice(incident('terminal.connection.failed', err(e), id));
      },
    });
    if (!transferred) view.open(id, offset);

    const typed = t.onData(data => {
      if (disposed) return;
      const made = madeByTerminal(data, keyData === data);
      keyData = null;
      if (view.handle !== null && ((!discard && !reconnecting) || (shown.current && writingInput))) {
        sendInput(view.handle, data, true, made);
      } else if (shown.current) {
        if (data === '\r' && !discard && !reconnecting && !inputLost.current) {
          pendingEnter.current = { id, retry: true };
        } else dropInput(data);
      }
    });
    const resized = t.onResize(({ cols, rows }) => { void sendSize(cols, rows); });

    const onPaste = (e: ClipboardEvent) => {
      const image = pastedImage(e.clipboardData);
      if (!image) return;
      e.preventDefault(); e.stopPropagation();
      image.arrayBuffer()
        .then(bytes => harnessApi.saveImage(id, bytes))
        .then(path => t.paste(`${shellQuote(path)} `))
        .catch(error => setNotice(incident('terminal.paste.failed', `Image paste failed: ${err(error)}`, id)));
    };
    // Capture phase: before xterm's own textarea handler pastes nothing
    element.addEventListener('paste', onPaste, true);

    // A session row dropped here: its reference is typed at the prompt, like a paste
    const dragged = (e: DragEvent) => !!e.dataTransfer?.types.includes(SESSION_DRAG_TYPE);
    const onDragOver = (e: DragEvent) => { if (dragged(e)) { e.preventDefault(); if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy'; } };
    const onDrop = (e: DragEvent) => {
      if (!dragged(e)) return;
      e.preventDefault(); e.stopPropagation();
      const reference = e.dataTransfer?.getData('text/plain');
      // Typed tasks are checked for a leading !, # or /; this always starts with the pointer
      if (reference?.startsWith('mcr:')) { t.paste(`${reference} `); t.focus(); }
    };
    element.addEventListener('dragover', onDragOver, true);
    element.addEventListener('drop', onDrop, true);

    // A right click on a selection offers Copy, Ask in a sub-session (an agent's) and Copy as task. Taken before
    // xterm's own handler, which would select the word under the pointer; a
    // right click without a selection is xterm's as before
    const onContextMenu = (e: MouseEvent) => {
      const text = t.hasSelection() ? t.getSelection() : '';
      if (!text.trim()) return;
      e.preventDefault(); e.stopPropagation();
      setMenu({ x: Math.min(e.clientX, window.innerWidth - 190), y: Math.min(e.clientY, window.innerHeight - 110), text });
    };
    element.addEventListener('contextmenu', onContextMenu, true);

    // Fit once the size has settled. Every new size reaches the agent as a
    // window change, and Claude Code and Codex repaint their whole transcript
    // for each one: fitting on every frame of a window drag floods the
    // terminal with repaints that keep flickering long after the drag.
    let settle: ReturnType<typeof setTimeout> | undefined;
    const observer = new ResizeObserver(() => {
      clearTimeout(settle);
      settle = setTimeout(() => { try { f.fit(); } catch { /* hidden */ } }, RESIZE_SETTLE_MS);
    });
    observer.observe(element);
    return () => {
      disposed = true;
      // A hidden pane gives up its handle. Drop bytes that have yet to be sent.
      inputQueue.length = 0;
      clearTimeout(settle);
      observer.disconnect();
      element.removeEventListener('paste', onPaste, true);
      element.removeEventListener('dragover', onDragOver, true);
      element.removeEventListener('drop', onDrop, true);
      element.removeEventListener('contextmenu', onContextMenu, true);
      t.textarea?.removeEventListener('focus', claim);
      if (terminalTask.current === mine) terminalTask.current = null;
      typed.dispose(); keyed.dispose(); resized.dispose(); links.dispose(); rendered.dispose(); switched.dispose(); reflowed.dispose();
      // The marks are this mount's: the next one marks the rows it draws
      [...marks].forEach(unmark);
      pointers.current = () => {};
      if (replacement.current?.view !== view) view.dispose();
      // Kept, not disposed: shown again it takes only what it missed
      t.element?.remove();
      // The same xterm retains its pending writes. A quick reattach can append
      // the continuation behind them without waiting for the parser or replaying.
      if (discard) t.dispose();
      else keep.put(id, { term: { term: t, fit: f }, offset });
      term.current = null; fit.current = null; resend.current = () => {};
    };
  }, [id, fresh]);

  useEffect(() => {
    // WebGL uses more memory in the Mac demos. Enable it on a trial build
    // with VITE_TERMINAL_WEBGL=1.
    if (active && term.current && import.meta.env.VITE_TERMINAL_WEBGL === '1') return tryWebgl(term.current);
  }, [active, id, fresh]);

  useEffect(() => {
    // A new font changes the cells' size, so the terminal is fitted again; once the setting has
    // settled, as for a pane resize, so that a size stepped through several values is one window change for the agent
    let settle: ReturnType<typeof setTimeout> | undefined;
    refitSoon.current = () => {
      clearTimeout(settle);
      settle = setTimeout(() => { try { fit.current?.fit(); } catch { /* hidden */ } }, RESIZE_SETTLE_MS);
    };
    const unsubscribe = useTerminalFont.subscribe((font, prev) => {
      if (font.family === prev.family && font.size === prev.size) return;
      const t = term.current;
      if (!t) return;
      applyFont(t, font);
      measureOnLoad(t, font);
      refitSoon.current();
    });
    return () => { clearTimeout(settle); refitSoon.current = () => {}; unsubscribe(); };
  }, []);

  // A session that started or ended, or a need opened or closed, changes which pointers are links
  useEffect(() => { pointers.current(); }, [isSession, needs]);

  useEffect(() => {
    if (!active) return;
    // Shown again: fit, and tell the agent the size even when it did not change here
    // (the session may have been resized from elsewhere while this pane was hidden)
    const frame = requestAnimationFrame(() => {
      if (document.hidden || !term.current) return;
      try { fit.current?.fit(); } catch { /* hidden */ }
      resend.current();
      term.current.refresh(0, term.current.rows - 1);
      if (takeFocus.current) term.current.focus();
    });
    return () => cancelAnimationFrame(frame);
  }, [active, id]);

  useEffect(() => {
    if (!focusAt) return;
    // After the click that asked for it: that click leaves the keyboard in the terminal it was made in
    const frame = requestAnimationFrame(() => { term.current?.focus(); sessions.current.onFocused?.(); });
    return () => cancelAnimationFrame(frame);
  }, [focusAt]);


  const copied = () => { setTask(null); say('Copied as a task: paste it into the session that is to do it.'); };

  return <div className="hs-terminal-wrap">
    <div className="hs-terminal-pad"><div className="hs-terminal" ref={host} onClick={() => term.current?.focus()} /></div>
    {(ended || notice) && <div className="hs-terminal-notice" role="status">{notice || 'The session ended.'}</div>}
    {menu && <Menu label="Selection" at={{ top: menu.y, left: menu.x }} focusIndex={1} onClose={() => setMenu(null)} items={[
      { label: 'Copy', onSelect: () => copyText(menu.text) },
      ...(ask ? [{ label: 'Ask in a sub-session…', onSelect: () => openTask(menu.text) }] : []),
      { label: 'Copy as task…', onSelect: () => openTask(menu.text, false) },
    ]}/>}
    {link && <ConfirmDialog title="Open this link in your browser?" confirmLabel="Open link" cancelIsDefault
      onCancel={() => setLink(null)} onConfirm={() => { setLink(null); browse(link.href); }}>
      <dl className="ck-link">
        <dt>Host</dt><dd>{link.host}</dd>
        <dt>Address</dt><dd>{link.href}</dd>
      </dl>
      <p>{link.why}</p>
    </ConfirmDialog>}
    {task !== null && <TaskCopyDialog source={id} name={name} excerpt={task} ask={asking ? ask : undefined} onDone={asked => { if (asked) setTask(null); else copied(); }} onCancel={() => setTask(null)}/>}
  </div>;
}

// App-wide reactive state: navigation, player snapshot, queue, scan progress and notices.
// Rust pushes changes as events; this module subscribes once and exposes plain runes.

import {
  commands,
  events,
  type Album,
  type MobileServerStatus,
  type NoticeLevel,
  type PlayerSnapshot,
  type Playlist,
  type QualityBadge,
  type QualityBatchEvent,
  type QualityFile,
  type QualityVerdict,
  type QueueItem,
  type ScanPhase,
  type SleepTimerEvent,
  type Settings,
  type TrackItem,
  type UpdateInfo,
} from "./bindings";
import { tick } from "svelte";
import { applyLanguage, t } from "./i18n.svelte";
import { plural } from "./format";
import { reducedMotion } from "./motion";
import { isFlagged } from "./quality";
import { markOnboardingCompleted, shouldShowWelcomeOnLaunch } from "./welcome";

export type View =
  | { kind: "home" }
  | { kind: "albums" }
  | { kind: "album"; id: number }
  | { kind: "artists" }
  | { kind: "artist"; id: number }
  | { kind: "songs" }
  | { kind: "favorites" }
  | { kind: "playlists" }
  | { kind: "playlist"; id: number }
  | { kind: "search" }
  | { kind: "now" }
  | { kind: "quality" }
  | { kind: "settings" }
  | { kind: "stats" };

/** What the quality page is checking: a library track, or a file picked from disk. */
export type QualityTarget = { kind: "track"; track: TrackItem } | { kind: "file"; file: QualityFile };

/** Notices from Rust are warnings or errors; the UI adds plain confirmations ("info"). */
export type Notice = { id: number; level: NoticeLevel | "info"; message: string };

/** A question the app asks in its modal dialog; see `AppState.ask`. */
export type DialogRequest = {
  title: string;
  message?: string;
  /** Shows a text field starting with this value; the answer is its trimmed text. */
  input?: string;
  confirm: string;
  /** The confirm button reads as destructive. */
  danger?: boolean;
  resolve: (answer: string | null) => void;
};

/**
 * The record flying between Now Playing's stage and the player pill when either view opens.
 * `from` and `to` are in viewport pixels; `to` is where the target settles once its own
 * entrance (the pill sliding up, the page fading in) has finished.
 */
export type DiscFlight = {
  from: DOMRect;
  to: DOMRect;
  target: "pill" | "stage";
  art: string | null;
  /** How the record looks at each end: the square cover style flies as a rounded square. */
  fromRound: boolean;
  toRound: boolean;
  /**
   * Set when the flying record reaches its target: the target shows from then on, underneath
   * it, and the flying copy fades away on top. Until then the target stays hidden.
   */
  landed?: boolean;
};

/** Where `el` will be once the transforms its ancestors are animating through have ended. */
function settledRect(el: HTMLElement): DOMRect {
  const r = el.getBoundingClientRect();
  let dx = 0;
  let dy = 0;
  for (let a: HTMLElement | null = el.parentElement; a; a = a.parentElement) {
    const t = getComputedStyle(a).transform;
    if (t && t !== "none") {
      const m = new DOMMatrix(t);
      dx += m.m41;
      dy += m.m42;
    }
  }
  return new DOMRect(r.left - dx, r.top - dy, r.width, r.height);
}

export type ScanState = {
  phase: ScanPhase | "idle";
  done: number;
  total: number;
  last: string | null;
  failures: string[];
};

/** The background loudness analysis, as its events describe it. */
export type LoudnessState = {
  running: boolean;
  done: number;
  total: number;
  /** Tracks still waiting for a measurement; `null` until known. */
  pending: number | null;
  /** Summary of the last finished pass. */
  last: string | null;
};

/** Controller bounds captured before navigating to Now Playing for shared-element morph. */
export type ControllerRect = {
  pill: { top: number; left: number; width: number; height: number; right: number; bottom: number };
  disc: { top: number; left: number; width: number; height: number };
};

/** Set while a View Transition animates the page, so the content's own entrance stays still. */
let viewTransitionRunning = false;
export function viewTransitionActive(): boolean {
  return viewTransitionRunning;
}

/**
 * Applies a view change. Only a change that morphs a shared cover (an album card into its
 * page, or back) runs inside a View Transition: it snapshots the whole window, freezing the
 * spinning disc and the live glass for its duration. Every other change swaps the view
 * directly and the content animates in by itself, so the sidebar and player stay live.
 */
function transition(change: () => void, morph: boolean) {
  const start =
    typeof document !== "undefined"
      ? (
          document as Document & {
            startViewTransition?: (cb: () => Promise<void>) => { finished: Promise<void> };
          }
        ).startViewTransition
      : undefined;
  if (!morph || !start || reducedMotion()) {
    change();
    tick().then(focusHeading);
    return;
  }
  viewTransitionRunning = true;
  const running = start.call(document, async () => {
    change();
    await tick();
    focusHeading();
  });
  running.finished.finally(() => {
    viewTransitionRunning = false;
  });
}

/**
 * Moves focus to the new view's heading: the clicked control is gone, and focus left on the
 * page body would drop screen-reader users at the top of the document.
 */
function focusHeading() {
  if (typeof document === "undefined") return;
  document.querySelector<HTMLElement>("[data-view-heading]")?.focus({ preventScroll: true });
}

/** Narrowest window that docks the inspector; below it the inspector floats over the page. */
const INSPECTOR_DOCK_MIN_PX = 1280;
/** Widest window that always shows the sidebar as an icon rail. */
const SIDEBAR_RAIL_MAX_PX = 1099;
const SIDEBAR_KEY = "sonder.sidebarCollapsed";

function readSidebarCollapsed(): boolean {
  try {
    return localStorage.getItem(SIDEBAR_KEY) === "1";
  } catch {
    return false;
  }
}

const emptySnapshot: PlayerSnapshot = {
  state: "stopped",
  index: null,
  elapsedMs: 0,
  durationMs: null,
  source: null,
  output: null,
  underruns: 0,
  volumeDb: null,
  signalPath: null,
  repeat: "off",
};

export class AppState {
  view = $state<View>({ kind: "home" });
  history = $state<View[]>([]);
  player = $state<PlayerSnapshot>(emptySnapshot);
  queue = $state<QueueItem[]>([]);
  queueOpen = $state(false);
  /**
   * Lyrics are open: on Now Playing in place of the title and badges, on every other page in
   * the inspector column.
   */
  lyricsOpen = $state(false);
  /** The window has room to dock the inspector beside the page instead of over it. */
  wide = $state(false);
  /** The window is too narrow for the full sidebar; it shows as an icon rail regardless. */
  narrow = $state(false);
  /** The user folded the sidebar into its icon rail; remembered on this machine. */
  sidebarCollapsed = $state(readSidebarCollapsed());
  /** The sidebar shows as an icon rail. */
  rail = $derived(this.sidebarCollapsed || this.narrow);
  /** What the right-hand inspector shows: one panel at a time, none on Now Playing's lyrics. */
  inspector = $derived<"queue" | "lyrics" | null>(
    this.queueOpen ? "queue" : this.lyricsOpen && this.view.kind !== "now" ? "lyrics" : null,
  );
  /**
   * The inspector sits beside the page, which narrows to make room for it. Now Playing keeps
   * its full width for the stage, so its queue stays a card over it.
   */
  docked = $derived(this.inspector != null && this.wide && this.view.kind !== "now");
  /** Now Playing shows the engine's stage-by-stage signal path under the transport. */
  signalPathOpen = $state(false);
  settings = $state<Settings>({ albumSort: "artist" });
  scan = $state<ScanState>({ phase: "idle", done: 0, total: 0, last: null, failures: [] });
  loudness = $state<LoudnessState>({ running: false, done: 0, total: 0, pending: null, last: null });
  /** The user started the current analysis from Settings, so even an empty result is news. */
  private loudnessAsked = false;
  notices = $state<Notice[]>([]);
  searchQuery = $state("");
  /** Bumped whenever the library index changes; views reload when it moves. */
  libraryVersion = $state(0);
  /** Every playlist, for the Playlists page and the row menus' "Add to playlist". */
  playlists = $state<Playlist[]>([]);
  /** Bumped after every playlist change made here; playlist pages reload when it moves. */
  playlistsVersion = $state(0);
  /** Paths of all favorited tracks for fast O(1) heart lookup across views. */
  favoritePaths = $state<Set<string>>(new Set());
  /** Bumped when favorites change; FavoritesView reloads on change. */
  favoritesVersion = $state(0);
  /** The question the modal dialog is showing, if any. */
  dialog = $state<DialogRequest | null>(null);
  /** Bumped when the editor saved new lyrics into a file; the lyrics panel reloads. */
  lyricsVersion = $state(0);
  /** The track whose tags the metadata editor is showing, if any. */
  editing = $state<TrackItem | null>(null);
  /** Whether the fullscreen first-run Welcome Setup wizard is currently open. */
  welcomeOpen = $state(false);
  /** What the quality page checks; it stays put while the user browses elsewhere. */
  qualityTarget = $state<QualityTarget | null>(null);
  /**
   * Verdicts that arrived since the track lists loaded, by track id. Lists show these over
   * the badge their `TrackItem` was loaded with, so a check shows without a reload.
   */
  qualityBadges = $state<Record<number, QualityBadge>>({});
  /** The running batch quality check; `null` when none runs. */
  qualityBatch = $state<QualityBatchEvent | null>(null);
  /** Verdicts of the running batch, for its closing summary. */
  private batchVerdicts: QualityVerdict[] = [];
  /** A newer release on GitHub, once a check has found one. */
  update = $state<UpdateInfo | null>(null);
  /** Download progress while an update installs; `null` otherwise. */
  updateProgress = $state<{ downloaded: number; total: number | null } | null>(null);
  /** What the sleep timer is set to. */
  sleep = $state<SleepTimerEvent>({ endsAtMs: null, endOfTrack: false, fired: false });
  /** Bumped when a play is recorded or the history is cleared; the Stats page reloads. */
  historyVersion = $state(0);

  current = $derived<QueueItem | null>(
    this.player.index != null ? (this.queue[this.player.index] ?? null) : null,
  );

  /**
   * Album summaries the user just clicked, so an album page can draw its header (and morph the
   * cover into it) before its track list has loaded.
   */
  albumPreview = new Map<number, Album>();

  /** The album whose cover morphs between its card and its page (the one last opened). */
  morphAlbumId = $state<number | null>(null);

  /** The record in flight between Now Playing and the player pill, if any. */
  flight = $state<DiscFlight | null>(null);

  /** Controller bounds captured before navigating to Now Playing. */
  controllerRect = $state<ControllerRect | null>(null);

  /** Set while Now Playing is running its exit animation, keeping the player bar ready underneath. */
  nowExiting = $state(false);

  /**
   * Before a view change that opens or leaves Now Playing: where the record is now. Returns
   * nothing when there is no record to fly (nothing playing), motion is reduced, or Grow From Cover is active.
   */
  private flightStart(next: View) {
    if (reducedMotion() || !this.current || typeof document === "undefined") return null;
    const growEnabled = this.settings.growFromCover ?? true;
    if (growEnabled) {
      // When grow from cover is active, the shared-element morph handles the transition.
      // DiscFlight should not fly over it.
      return null;
    }
    const leaving = this.view.kind === "now" && next.kind !== "now";
    const entering = this.view.kind !== "now" && next.kind === "now";
    if (!leaving && !entering) return null;
    const el = document.querySelector<HTMLElement>(leaving ? '[data-flight="stage"]' : '[data-flight="pill"]');
    if (!el) return null;
    const isRound = (this.settings.coverStyle ?? "vinyl") === "vinyl";
    return {
      from: el.getBoundingClientRect(),
      target: leaving ? ("pill" as const) : ("stage" as const),
      fromRound: leaving ? isRound : true,
      toRound: leaving ? true : isRound,
    };
  }

  /** After the change: finds where the record lands and launches the flight. */
  private flightLaunch(start: ReturnType<AppState["flightStart"]>) {
    if (!start) return;
    tick().then(() => {
      const el = document.querySelector<HTMLElement>(`[data-flight="${start.target}"]`);
      if (!el) return;
      this.flight = { ...start, to: settledRect(el), art: this.current?.art ?? null };
    });
  }

  /** Which way the last track change went through the queue: 1 forward, -1 back. */
  trackDirection = $state<1 | -1>(1);

  /** The open page's own colour (an album's or artist's cover), washed over the glass. */
  pageWash = $state<string | null>(null);

  /** Colour washed over the glass chrome: the open page's, else the playing cover's. */
  wash = $derived(this.pageWash ?? this.current?.artColors[0] ?? null);

  private nextNotice = 1;
  /** Auto-dismiss timers; paused while the pointer or focus is on a notice. */
  private noticeTimers = new Map<number, { left: number; started: number; handle: number }>();

  private setPlayer(next: PlayerSnapshot) {
    const prev = this.player.index;
    if (next.index != null && prev != null && next.index !== prev) {
      this.trackDirection = next.index > prev ? 1 : -1;
    }
    this.player = next;
  }

  go(view: View) {
    if (JSON.stringify(view) === JSON.stringify(this.view)) return;
    if (view.kind === "now" && typeof document !== "undefined") {
      const pillEl = document.querySelector<HTMLElement>(".dock .pill");
      const discEl = document.querySelector<HTMLElement>('[data-flight="pill"]');
      if (pillEl) {
        const pr = pillEl.getBoundingClientRect();
        const dr = discEl ? discEl.getBoundingClientRect() : { top: pr.top + 6, left: pr.left + 8, width: 48, height: 48 };
        this.controllerRect = {
          pill: { top: pr.top, left: pr.left, width: pr.width, height: pr.height, right: pr.right, bottom: pr.bottom },
          disc: { top: dr.top, left: dr.left, width: dr.width, height: dr.height },
        };
      }
    }
    // The card the user clicked set morphAlbumId; its cover morphs into the album page.
    const morph = view.kind === "album" && view.id === this.morphAlbumId;
    const flight = this.flightStart(view);
    if (view.kind !== "now") this.signalPathOpen = false;
    transition(() => {
      this.history.push(this.view);
      if (this.history.length > 50) this.history.shift();
      this.view = view;
    }, morph);
    this.flightLaunch(flight);
  }

  /** Opens Search (or focuses its input when already on the Search view). */
  openSearch() {
    this.go({ kind: "search" });
    if (typeof document === "undefined") return;
    void tick().then(() => {
      document.querySelector<HTMLInputElement>(".field.search input")?.focus();
    });
  }

  back() {
    const prev = this.history.at(-1);
    // History is empty only while the initial Home view is showing, so there is nothing to do.
    if (!prev) return;
    // Leaving the album page the cover morphed into: it morphs back into its card.
    const morph = this.view.kind === "album" && this.view.id === this.morphAlbumId;
    const flight = this.flightStart(prev);
    if (prev.kind !== "now") this.signalPathOpen = false;
    transition(() => {
      this.history.pop();
      this.view = prev;
    }, morph);
    this.flightLaunch(flight);
  }

  /** Folds the sidebar into its icon rail or opens it out, and remembers the choice. */
  toggleSidebar() {
    this.sidebarCollapsed = !this.sidebarCollapsed;
    try {
      localStorage.setItem(SIDEBAR_KEY, this.sidebarCollapsed ? "1" : "0");
    } catch {
      // storage blocked: the choice lasts for this session only
    }
  }

  /** Opens or closes the queue. One panel at a time, on Now Playing too, so no toggle can
   * claim a panel that is not showing. */
  toggleQueue() {
    const open = !this.queueOpen;
    if (open) this.lyricsOpen = false;
    this.queueOpen = open;
  }

  /** Opens or closes the lyrics. One panel at a time, as with the queue. */
  toggleLyrics() {
    const open = !this.lyricsOpen;
    if (open) this.queueOpen = false;
    this.lyricsOpen = open;
  }

  /** Closes the open inspector and puts focus back on the toggle that opened it. */
  closeInspector() {
    const was = this.inspector;
    if (!was) return;
    if (was === "queue") this.queueOpen = false;
    else this.lyricsOpen = false;
    // After the panel is gone, so the button that takes focus is the one the user can see.
    void tick().then(() => {
      const selector = was === "queue" ? "[data-queue-toggle]" : "[data-lyrics-toggle]";
      [...document.querySelectorAll<HTMLElement>(selector)]
        .find((el) => !el.closest("[inert]"))
        ?.focus();
    });
  }

  notify(level: Notice["level"], message: string) {
    const id = this.nextNotice++;
    this.notices.push({ id, level, message });
    this.startNoticeTimer(id, level === "error" ? 10_000 : 6_000);
  }

  /** Opens the metadata editor for `track`. */
  editTags(track: TrackItem) {
    this.editing = track;
  }

  /** Closes the metadata editor. */
  closeEditor() {
    this.editing = null;
  }

  /** Opens the Welcome Setup wizard on demand (e.g. from Settings). */
  openWelcomeSetup() {
    this.welcomeOpen = true;
  }

  /** Closes the Welcome Setup wizard and persists onboarding completion. */
  async completeWelcomeSetup() {
    this.welcomeOpen = false;
    if (!this.settings.onboardingCompleted) {
      await this.patchSettings(markOnboardingCompleted);
    }
  }

  /** Opens the quality page on `track`. */
  checkQuality(track: TrackItem) {
    this.qualityTarget = { kind: "track", track };
    this.go({ kind: "quality" });
  }

  /**
   * Asks for an audio file and makes it the quality page's target. A file that is in the
   * library becomes that track (looked up in `tracks`), so its result is cached and badged.
   */
  async pickQualityFile(tracks: TrackItem[]) {
    const file = await this.run(commands.qualityPickFile());
    if (!file) return;
    const track = file.trackId != null ? tracks.find((tr) => tr.id === file.trackId) : undefined;
    this.qualityTarget = track ? { kind: "track", track } : { kind: "file", file };
  }

  /** The quality verdict to show for `track`: the newest known one, if any. */
  qualityOf(track: TrackItem): QualityBadge | null {
    return this.qualityBadges[track.id] ?? track.quality;
  }

  /** Queues tracks for a batch quality check; its events update `qualityBatch`. */
  async checkQualityBatch(trackIds: number[]) {
    if (!trackIds.length) return;
    await this.run(commands.qualityCheckBatch(trackIds));
  }

  cancelQualityBatch() {
    void this.run(commands.qualityCancelBatch());
  }

  private qualityBatchChanged(next: QualityBatchEvent) {
    if (next.running) {
      if (!this.qualityBatch) this.batchVerdicts = [];
      this.qualityBatch = next;
      return;
    }
    const flagged = this.batchVerdicts.filter(isFlagged).length;
    this.batchVerdicts = [];
    this.qualityBatch = null;
    if (next.cancelled) {
      this.notify("info", t("quality.batchCancelled", { done: next.done, total: next.total }));
    } else if (next.total) {
      this.notify(
        "info",
        t("quality.batchDone", { count: next.done, flagged }) +
          (next.failed ? t("quality.batchFailed", { count: next.failed }) : ""),
      );
    }
  }

  private startNoticeTimer(id: number, ms: number) {
    const handle = window.setTimeout(() => this.dismiss(id), ms);
    this.noticeTimers.set(id, { left: ms, started: performance.now(), handle });
  }

  /** Holds every notice on screen while the user reads or interacts with one. */
  pauseNotices() {
    const now = performance.now();
    for (const [id, t] of this.noticeTimers) {
      window.clearTimeout(t.handle);
      this.noticeTimers.set(id, { ...t, left: Math.max(1500, t.left - (now - t.started)), handle: 0 });
    }
  }

  resumeNotices() {
    for (const [id, t] of [...this.noticeTimers]) {
      if (t.handle === 0) this.startNoticeTimer(id, t.left);
    }
  }

  dismiss(id: number) {
    const timer = this.noticeTimers.get(id);
    if (timer) window.clearTimeout(timer.handle);
    this.noticeTimers.delete(id);
    this.notices = this.notices.filter((n) => n.id !== id);
  }

  /**
   * Asks a question in the modal dialog. Resolves to the field's trimmed text (or "" without
   * a field) when confirmed, and to `null` when cancelled.
   */
  ask(request: Omit<DialogRequest, "resolve">): Promise<string | null> {
    this.dialog?.resolve(null);
    return new Promise((resolve) => {
      this.dialog = { ...request, resolve };
    });
  }

  answer(value: string | null) {
    const open = this.dialog;
    this.dialog = null;
    open?.resolve(value);
  }

  async refreshPlaylists() {
    const list = await this.run(commands.libraryPlaylists());
    if (list) this.playlists = list;
  }

  /** Reloads everything that shows playlists after a change. */
  playlistsChanged() {
    this.playlistsVersion++;
    return this.refreshPlaylists();
  }

  /** Asks for a name and creates a playlist; returns it, or nothing when cancelled. */
  async createPlaylist(): Promise<Playlist | undefined> {
    const name = await this.ask({ title: t("common.newPlaylist"), input: "", confirm: t("playlist.create") });
    if (!name) return undefined;
    const created = await this.run(commands.playlistCreate(name));
    if (created) await this.playlistsChanged();
    return created;
  }

  async addToPlaylist(playlist: Pick<Playlist, "id" | "name">, trackIds: number[]) {
    const added = await this.run(commands.playlistAddTracks(playlist.id, trackIds));
    if (added == null) return;
    await this.playlistsChanged();
    this.notify("info", t("playlist.added", { count: added, name: playlist.name }));
  }

  /** Picks an M3U/M3U8 file, creates a playlist from it and opens it. */
  async importM3u() {
    const imported = await this.run(commands.playlistImportM3u());
    if (!imported) return;
    await this.playlistsChanged();
    const { playlist, added, missing, skipped } = imported;
    const extra = [
      missing ? t("m3u.missing", { count: missing }) : "",
      skipped ? t("m3u.skipped", { count: skipped }) : "",
    ].filter(Boolean);
    this.notify(
      missing || skipped ? "warning" : "info",
      t("m3u.imported", { name: playlist.name, count: added }) + (extra.length ? ` — ${extra.join(" · ")}` : ""),
    );
    this.go({ kind: "playlist", id: playlist.id });
  }

  /** Saves a playlist as an M3U8 file the user picks. */
  async exportM3u(playlist: Pick<Playlist, "id" | "name">) {
    const saved = await this.run(commands.playlistExportM3u(playlist.id));
    if (saved) this.notify("info", t("m3u.exported", { file: saved.split(/[\\/]/).pop() ?? saved }));
  }

  async saveQueueAsPlaylist(name: string): Promise<Playlist | undefined> {
    const trimmed = name.trim();
    if (!trimmed || !this.queue.length) return undefined;
    const created = await this.run(commands.playlistCreateFromQueue(trimmed));
    if (created) {
      await this.playlistsChanged();
      this.notify("info", t("queue.savedPlaylist", { name: created.name }));
    }
    return created;
  }

  isFavorite(path: string | null | undefined): boolean {
    return path ? this.favoritePaths.has(path) : false;
  }

  async refreshFavorites() {
    const paths = await commands.libraryFavoritePaths().catch(() => null);
    if (!paths) return;
    this.favoritePaths = new Set(paths);
    this.favoritesVersion++;
  }

  async toggleFavorite(path: string): Promise<boolean | undefined> {
    if (!path) return undefined;
    const fav = await this.run(commands.libraryToggleFavorite(path));
    if (fav === undefined) return undefined;
    const next = new Set(this.favoritePaths);
    if (fav) next.add(path);
    else next.delete(path);
    this.favoritePaths = next;
    this.favoritesVersion++;
    return fav;
  }

  async openExternalPaths(paths: string[]): Promise<number | undefined> {
    if (!paths.length) return 0;
    const count = await this.run(commands.playerOpenPaths(paths));
    if (count && count > 0) this.go({ kind: "now" });
    return count;
  }

  async revealInFolder(path: string) {
    if (!path) return;
    await this.run(commands.revealInFolder(path));
  }

  /** Sets the sleep timer: minutes from now, the end of the current track, or off. */
  async setSleep(minutes: number | null, endOfTrack = false) {
    const next = await this.run(commands.sleepTimerSet(minutes, endOfTrack));
    if (next) this.sleep = next;
  }

  /** Runs a command, turning a rejection into a notice. */
  async run<T>(work: Promise<T>): Promise<T | undefined> {
    try {
      return await work;
    } catch (err) {
      this.notify("error", typeof err === "string" ? err : String(err));
      return undefined;
    }
  }

  async init() {
    const roomy = window.matchMedia(`(min-width: ${INSPECTOR_DOCK_MIN_PX}px)`);
    this.wide = roomy.matches;
    roomy.addEventListener("change", (e) => (this.wide = e.matches));
    const cramped = window.matchMedia(`(max-width: ${SIDEBAR_RAIL_MAX_PX}px)`);
    this.narrow = cramped.matches;
    cramped.addEventListener("change", (e) => (this.narrow = e.matches));
    await Promise.all([
      events.playerStateEvent.listen((e) => this.setPlayer(e.payload)),
      events.queueChangedEvent.listen((e) => (this.queue = e.payload)),
      events.favoritesChangedEvent.listen(() => void this.refreshFavorites()),
      events.noticeEvent.listen((e) => this.notify(e.payload.level, e.payload.message)),
      events.libraryChangedEvent.listen(() => this.libraryVersion++),
      events.scanProgressEvent.listen((e) => {
        this.scan = { ...this.scan, ...e.payload };
      }),
      events.scanFinishedEvent.listen((e) => {
        const r = e.payload;
        const last = r.error
          ? t("scan.failed", { error: r.error })
          : t("scan.summary", { added: r.added, updated: r.updated, removed: r.removed }) +
            (r.failureCount ? t("scan.unreadable", { count: r.failureCount }) : "");
        this.scan = { phase: "idle", done: 0, total: 0, last, failures: r.failures };
        if (r.error) this.notify("error", last);
      }),
      events.loudnessProgressEvent.listen((e) => {
        this.loudness = { ...this.loudness, running: true, done: e.payload.done, total: e.payload.total };
      }),
      events.loudnessFinishedEvent.listen((e) => {
        const r = e.payload;
        const didWork = r.tracks || r.albums || r.failed;
        // The backend already raised a notice for a failed pass. Scans and folder changes
        // queue passes too: one that found nothing keeps the result the user last saw,
        // unless the user asked for it.
        const last =
          r.error ??
          (didWork
            ? t("loudness.summary", { tracks: plural(r.tracks, "track"), albums: plural(r.albums, "album") }) +
              (r.failed ? t("loudness.unreadable", { count: r.failed }) : "")
            : this.loudnessAsked
              ? t("loudness.nothing")
              : this.loudness.last);
        this.loudnessAsked = false;
        this.loudness = { running: false, done: 0, total: 0, pending: r.error ? this.loudness.pending : r.pending, last };
      }),
      events.qualityCheckedEvent.listen((e) => {
        const { trackId, verdict, confidence } = e.payload;
        this.qualityBadges[trackId] = { verdict, confidence };
        if (this.qualityBatch) this.batchVerdicts.push(verdict);
      }),
      events.qualityBatchEvent.listen((e) => this.qualityBatchChanged(e.payload)),
      events.historyChangedEvent.listen(() => this.historyVersion++),
      events.sleepTimerEvent.listen((e) => {
        this.sleep = e.payload;
        if (e.payload.fired) this.notify("info", t("sleep.fired"));
      }),
      events.updateAvailableEvent.listen((e) => this.updateFound(e.payload.update)),
      events.updateProgressEvent.listen((e) => {
        if (this.updateProgress) this.updateProgress = e.payload;
      }),
    ]);
    // The launch check may have finished before the listener above was attached.
    void commands
      .updatePending()
      .then((found) => {
        if (found && !this.update) this.updateFound(found);
      })
      .catch(() => {});
    const [player, queue, settings, scanning, analyzing, pending, favPaths] = await Promise.all([
      commands.playerSnapshot(),
      commands.queueItems(),
      commands.settingsGet(),
      commands.libraryIsScanning(),
      commands.libraryIsAnalyzing(),
      // The only start-up call that reads the database: a failure leaves the count unknown
      // instead of failing the whole start-up.
      commands.libraryLoudnessPending().catch(() => null),
      commands.libraryFavoritePaths().catch(() => [] as string[]),
    ]);
    this.player = player;
    this.queue = queue;
    this.settings = settings;
    this.welcomeOpen = shouldShowWelcomeOnLaunch(settings);
    this.favoritePaths = new Set(favPaths);
    applyLanguage(settings.language);
    if (scanning && this.scan.phase === "idle") this.scan = { ...this.scan, phase: "walking" };
    this.loudness = { ...this.loudness, running: this.loudness.running || analyzing, pending };
    // Not part of start-up: a failure only leaves the row menus without playlists.
    void this.refreshPlaylists();
    // A sleep timer set before the window reloaded keeps running in the backend.
    void commands
      .sleepTimerGet()
      .then((sleep) => (this.sleep = sleep))
      .catch(() => {});
    // A batch may still run from before the window reloaded.
    void commands
      .qualityBatchStatus()
      .then((status) => {
        if (status.running && !this.qualityBatch) this.qualityBatch = status;
      })
      .catch(() => {});
  }

  private updateFound(found: UpdateInfo) {
    this.update = found;
    this.notify("info", t("update.notice", { version: found.version }));
  }

  /** Asks GitHub for a newer release. Returns `undefined` when the check failed. */
  async checkForUpdate(): Promise<UpdateInfo | null | undefined> {
    const found = await this.run(commands.updateCheck());
    if (found !== undefined) this.update = found;
    return found;
  }

  /** Downloads and installs `update`; Sonder restarts when it succeeds. */
  async installUpdate() {
    if (!this.update || this.updateProgress) return;
    this.updateProgress = { downloaded: 0, total: null };
    await this.run(commands.updateInstall());
    // Reached only when the install failed: a successful one restarts the app.
    this.updateProgress = null;
  }

  /** Starts (or queues) a loudness analysis pass; its events update `loudness`. */
  async analyzeLoudness() {
    this.loudnessAsked = true;
    this.loudness = { ...this.loudness, running: true, last: null };
    await this.run(commands.libraryAnalyzeLoudness());
  }

  /** Serializes settings writes and device switches so rapid toggles never race on stale snapshots. */
  private settingsQueue: Promise<unknown> = Promise.resolve();
  /** Monotonic counter so an older in-flight `settingsSet` response never overwrites newer edits. */
  private settingsSeq = 0;

  /**
   * Applies a partial update to `this.settings` synchronously and persists it through the
   * serialized settings queue, preventing concurrent writes from clobbering each other.
   */
  patchSettings(patch: Partial<Settings> | ((current: Settings) => Settings)): Promise<Settings | undefined> {
    const next = typeof patch === "function" ? patch(this.settings) : { ...this.settings, ...patch };
    return this.saveSettings(next);
  }

  /**
   * Switches the active output device on the backend and keeps `this.settings.outputDevice`
   * in sync so subsequent `settingsSet` calls never overwrite the chosen device.
   */
  selectDevice(id: string): Promise<boolean> {
    const work = this.settingsQueue.then(async () => {
      const ok = await this.run(commands.deviceSelect(id));
      if (ok === undefined) return false;
      this.settings = { ...this.settings, outputDevice: id };
      return true;
    });
    this.settingsQueue = work.catch(() => {});
    return work;
  }

  /**
   * Toggles the mobile streaming server through the serialized settings queue and syncs
   * `this.settings.mobileServer` so subsequent `settingsSet` calls never clobber it.
   */
  setMobileServerEnabled(enabled: boolean): Promise<MobileServerStatus | undefined> {
    const work = this.settingsQueue.then(async () => {
      const status = await this.run(commands.mobileServerSetEnabled(enabled));
      if (!status) return undefined;
      this.settings = {
        ...this.settings,
        mobileServer: {
          ...this.settings.mobileServer,
          enabled: status.enabled,
          port: status.port,
        },
      };
      return status;
    });
    this.settingsQueue = work.catch(() => {});
    return work;
  }

  /**
   * Updates the mobile streaming server port through the serialized settings queue and syncs
   * `this.settings.mobileServer` so subsequent `settingsSet` calls never clobber it.
   */
  setMobileServerPort(port: number): Promise<MobileServerStatus | undefined> {
    const work = this.settingsQueue.then(async () => {
      const status = await this.run(commands.mobileServerSetPort(port));
      if (!status) return undefined;
      this.settings = {
        ...this.settings,
        mobileServer: {
          ...this.settings.mobileServer,
          enabled: status.enabled,
          port: status.port,
        },
      };
      return status;
    });
    this.settingsQueue = work.catch(() => {});
    return work;
  }

  /** Saves settings on the backend; the saved copy, or nothing when the save failed. */
  saveSettings(next: Settings): Promise<Settings | undefined> {
    const seq = ++this.settingsSeq;
    this.settings = next;
    applyLanguage(next.language);
    const work = this.settingsQueue.then(async () => {
      const saved = await this.run(commands.settingsSet(this.settings));
      if (saved && seq === this.settingsSeq) {
        this.settings = saved;
        applyLanguage(saved.language);
      }
      return saved;
    });
    this.settingsQueue = work.catch(() => {});
    return work;
  }
}

export const app = new AppState();

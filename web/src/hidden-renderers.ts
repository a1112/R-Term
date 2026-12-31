// Keep brief tab/zoom reversals from tearing down WebGL, without retaining a
// renderer for every background session. The budget counts physical screen
// pixels (not CSS pixels or a claim about total GPU allocation).
const MAX_HIDDEN_PANES = 2;
const MAX_HIDDEN_PIXELS = 8 * 1024 * 1024;
const RETENTION_MS = 2500;

export class HiddenRenderers<T> {
  private readonly entries = new Map<T, { timer: ReturnType<typeof setTimeout>; pixels: number }>();
  private pixels = 0;

  constructor(private readonly release: (pane: T) => void) {}

  keep(pane: T, pixels: number): void {
    this.forget(pane);
    if (!(pixels > 0 && pixels <= MAX_HIDDEN_PIXELS)) {
      this.release(pane);
      return;
    }
    while (this.entries.size >= MAX_HIDDEN_PANES || this.pixels + pixels > MAX_HIDDEN_PIXELS) {
      this.evict(this.entries.keys().next().value!);
    }
    const timer = setTimeout(() => this.evict(pane), RETENTION_MS);
    this.entries.set(pane, { timer, pixels });
    this.pixels += pixels;
  }

  forget(pane: T): void {
    const entry = this.entries.get(pane);
    if (!entry) return;
    clearTimeout(entry.timer);
    this.entries.delete(pane);
    this.pixels -= entry.pixels;
  }

  clear(): void {
    for (const pane of this.entries.keys()) this.evict(pane);
  }

  private evict(pane: T): void {
    this.forget(pane);
    this.release(pane);
  }
}

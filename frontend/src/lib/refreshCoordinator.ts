export interface NormalRefreshHandle {
  readonly gen: number;
  readonly seq: number;
  readonly signal: AbortSignal;
  isCurrent: () => boolean;
  isLatestNormal: () => boolean;
  finish: () => void;
  cancel: () => void;
}

export interface SilentRefreshHandle {
  readonly gen: number;
  readonly signal: AbortSignal;
  isCurrent: () => boolean;
  finish: () => void;
}

export interface MutationHandle {
  readonly gen: number;
  finish: () => void;
}

export type SilentRunner = (handle: SilentRefreshHandle) => Promise<void> | void;

/**
 * Coordinates foreground loads, background SSE/resync reloads, and mutating requests
 * for a single data source so background GETs never race ahead of newer foreground fetches,
 * never wipe post-mutation UI state, and never wedge loading spinners.
 */
export class RefreshCoordinator {
  private generation = 0;
  private normalSeq = 0;
  private normalInFlight = 0;
  private mutationInFlight = 0;
  private deferredSilent = false;
  private deferredRunner: SilentRunner | null = null;
  private activeNormalController: AbortController | null = null;
  private activeSilentController: AbortController | null = null;
  private disposed = false;

  beginNormal(abortPreviousNormal = true): NormalRefreshHandle {
    this.abortSilent();
    if (abortPreviousNormal) {
      this.abortNormal();
    }
    this.deferredSilent = false;
    const gen = ++this.generation;
    const seq = ++this.normalSeq;
    this.normalInFlight += 1;
    const controller = new AbortController();
    this.activeNormalController = controller;
    let finished = false;

    const finish = () => {
      if (finished) return;
      finished = true;
      this.normalInFlight = Math.max(0, this.normalInFlight - 1);
      if (this.activeNormalController === controller) {
        this.activeNormalController = null;
      }
      this.flushDeferred();
    };

    const cancel = () => {
      finish();
      if (!controller.signal.aborted) {
        controller.abort();
      }
    };

    return {
      gen,
      seq,
      signal: controller.signal,
      isCurrent: () => !this.disposed && gen === this.generation && !controller.signal.aborted,
      isLatestNormal: () => !this.disposed && seq === this.normalSeq && !controller.signal.aborted,
      finish,
      cancel,
    };
  }

  beginMutation(): MutationHandle {
    this.abortSilent();
    const gen = ++this.generation;
    this.mutationInFlight += 1;
    this.deferredSilent = false;
    let finished = false;

    return {
      gen,
      finish: () => {
        if (finished) return;
        finished = true;
        this.mutationInFlight = Math.max(0, this.mutationInFlight - 1);
        this.flushDeferred();
      },
    };
  }

  async runMutation<T>(fn: (gen: number) => Promise<T>): Promise<T> {
    const handle = this.beginMutation();
    try {
      return await fn(handle.gen);
    } finally {
      handle.finish();
    }
  }

  requestSilent(runner: SilentRunner): void {
    if (this.disposed) return;
    this.deferredRunner = runner;
    if (this.normalInFlight > 0 || this.mutationInFlight > 0) {
      this.deferredSilent = true;
      return;
    }
    this.deferredSilent = false;
    this.abortSilent();

    const gen = this.generation;
    const controller = new AbortController();
    this.activeSilentController = controller;
    let finished = false;

    const finish = () => {
      if (finished) return;
      finished = true;
      if (this.activeSilentController === controller) {
        this.activeSilentController = null;
      }
    };

    const handle: SilentRefreshHandle = {
      gen,
      signal: controller.signal,
      isCurrent: () => !this.disposed && gen === this.generation && !controller.signal.aborted,
      finish,
    };

    Promise.resolve(runner(handle)).finally(finish);
  }

  cancelSilent(): void {
    this.deferredSilent = false;
    this.deferredRunner = null;
    this.abortSilent();
  }

  resetDisposed(): void {
    this.disposed = false;
    this.normalInFlight = 0;
    this.mutationInFlight = 0;
    this.deferredSilent = false;
    this.deferredRunner = null;
  }

  dispose(): void {
    this.disposed = true;
    this.deferredSilent = false;
    this.deferredRunner = null;
    this.abortSilent();
    this.abortNormal();
  }

  private abortNormal(): void {
    if (this.activeNormalController && !this.activeNormalController.signal.aborted) {
      this.activeNormalController.abort();
    }
    this.activeNormalController = null;
  }

  private abortSilent(): void {
    if (this.activeSilentController && !this.activeSilentController.signal.aborted) {
      this.activeSilentController.abort();
    }
    this.activeSilentController = null;
  }

  private flushDeferred(): void {
    if (this.disposed || this.normalInFlight > 0 || this.mutationInFlight > 0 || !this.deferredSilent) {
      return;
    }
    const runner = this.deferredRunner;
    this.deferredSilent = false;
    if (!runner) return;
    Promise.resolve().then(() => {
      if (!this.disposed) {
        this.requestSilent(runner);
      }
    });
  }
}

/**
 * One pending host session per clip editor item. A close in progress never hands its token to
 * a new editor for the same ID: the new editor waits, then uses a fresh token if needed.
 */
export class ClipPendingEditSessions {
  private readonly sessions = new Map<string, string>();
  private readonly starts = new Map<string, Promise<string>>();
  private readonly closes = new Map<string, Promise<void>>();
  private readonly create: (itemId: string) => Promise<string>;
  private readonly release: (sessionId: string) => Promise<void>;

  constructor(
    create: (itemId: string) => Promise<string>,
    release: (sessionId: string) => Promise<void>
  ) {
    this.create = create;
    this.release = release;
  }

  has(itemId: string): boolean {
    return this.sessions.has(itemId);
  }

  starting(itemId: string): Promise<string> | undefined {
    return this.starts.get(itemId);
  }

  closing(itemId: string): Promise<void> | undefined {
    return this.closes.get(itemId);
  }

  async begin(itemId: string): Promise<string> {
    const closing = this.closes.get(itemId);
    if (closing) {
      const previous = this.sessions.get(itemId);
      try {
        await closing;
      } catch {
        // The DELETE response is uncertain. The host may still hold the old pending owner;
        // keep it there and establish a new token before exposing a new draft.
        if (this.sessions.get(itemId) === previous) this.sessions.delete(itemId);
      }
    }
    const existing = this.sessions.get(itemId);
    if (existing) return existing;
    const starting = this.starts.get(itemId);
    if (starting) return starting;
    const request = this.create(itemId).then((sessionId) => {
      if (!sessionId) throw new Error("无法建立编辑会话。");
      this.sessions.set(itemId, sessionId);
      return sessionId;
    });
    this.starts.set(itemId, request);
    void request.then(
      () => this.starts.delete(itemId),
      () => this.starts.delete(itemId)
    );
    return request;
  }

  end(
    itemId: string,
    waitForWrites: () => Promise<void>,
    canRelease: () => boolean
  ): Promise<void> {
    const closing = this.closes.get(itemId);
    if (closing) return closing;
    const sessionId = this.sessions.get(itemId);
    if (!sessionId) return Promise.resolve();

    // Publish the close before any await. A new begin waits for it and cannot reuse a token
    // that is already being deleted.
    const request = Promise.resolve().then(async () => {
      await waitForWrites();
      if (!canRelease()) return;
      try {
        await this.release(sessionId);
      } catch (error) {
        // A lost DELETE response cannot prove whether the host released this owner.
        // Keep the host's possible pending operation, but never hand its token to a
        // later editor that begins after this closing promise has already settled.
        if (this.sessions.get(itemId) === sessionId) this.sessions.delete(itemId);
        throw error;
      }
      if (this.sessions.get(itemId) === sessionId) this.sessions.delete(itemId);
    });
    this.closes.set(itemId, request);
    void request.then(
      () => {
        if (this.closes.get(itemId) === request) this.closes.delete(itemId);
      },
      () => {
        if (this.closes.get(itemId) === request) this.closes.delete(itemId);
      }
    );
    return request;
  }
}

import { clipApi } from "./apiClient";

/** One host owner for a favorite dialog or mutation. An uncertain write keeps its owner. */
export class PendingFavorOperation {
  private uncertainWrite = false;
  private released = false;

  constructor(private readonly sessionId: string) {}

  async write<T>(action: () => Promise<T>): Promise<T> {
    if (this.released || this.uncertainWrite)
      throw new Error("收藏操作状态未确认，已暂停后续写入。");
    try {
      return await action();
    } catch (error) {
      // The request may have reached the host despite a lost response. Its owner must
      // remain pending even if this dialog subsequently closes or the user retries.
      this.uncertainWrite = true;
      throw error;
    }
  }

  async release(): Promise<boolean> {
    if (this.uncertainWrite) return false;
    if (this.released) return true;
    await clipApi.deleteWebSession(this.sessionId);
    this.released = true;
    return true;
  }
}

export async function beginPendingFavorItem(id: string): Promise<PendingFavorOperation> {
  const { sessionId } = await clipApi.createFavorEditWebSession(id);
  return new PendingFavorOperation(sessionId);
}

export async function beginUnknownFavorOperation(): Promise<PendingFavorOperation> {
  const { sessionId } = await clipApi.createUnknownFavorWebSession();
  return new PendingFavorOperation(sessionId);
}

export async function withUnknownFavorOperation<T>(
  action: (owner: PendingFavorOperation) => Promise<T>
): Promise<T> {
  const owner = await beginUnknownFavorOperation();
  try {
    return await action(owner);
  } finally {
    // A failed write leaves the owner unknown. Cancellation or read-only failure can
    // release it, and a confirmed write waits for the host persistence barrier.
    await owner.release();
  }
}

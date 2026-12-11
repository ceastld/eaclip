import { useCallback, useEffect, useRef, useState } from "react";
import { clipApi } from "../core/apiClient";
import { beginPendingFavorItem, type PendingFavorOperation } from "../core/pendingFavorOperation";

type RenameTarget = { id: string; title: string };

export function useFavoriteTitleRenameSession(
  onChanged: () => Promise<void> | void,
  onError: (error: unknown) => void
): {
  target: RenameTarget | null;
  title: string;
  setTitle: (title: string) => void;
  busy: boolean;
  open: (target: RenameTarget) => void;
  close: () => void;
  submit: () => void;
} {
  const [target, setTarget] = useState<RenameTarget | null>(null);
  const [title, setTitle] = useState("");
  const [busy, setBusy] = useState(false);
  const leaseRef = useRef<PendingFavorOperation | null>(null);
  const generationRef = useRef(0);
  const busyRef = useRef(false);
  const onChangedRef = useRef(onChanged);
  const onErrorRef = useRef(onError);
  onChangedRef.current = onChanged;
  onErrorRef.current = onError;

  useEffect(() => () => {
    generationRef.current += 1;
    const lease = leaseRef.current;
    leaseRef.current = null;
    // An unmounted dialog has no draft left. If an UPDATE is uncertain, release()
    // deliberately retains its host owner.
    if (!busyRef.current && lease)
      void lease.release().catch((error: unknown) => onErrorRef.current(error));
  }, []);

  const close = useCallback((): void => {
    if (busyRef.current) return;
    generationRef.current += 1;
    const lease = leaseRef.current;
    leaseRef.current = null;
    setTarget(null);
    setTitle("");
    if (lease)
      void lease.release().catch((error: unknown) => onErrorRef.current(error));
  }, []);

  const open = useCallback((next: RenameTarget): void => {
    if (busyRef.current) return;
    const generation = ++generationRef.current;
    const previous = leaseRef.current;
    leaseRef.current = null;
    setTarget(null);
    if (previous)
      void previous.release().catch((error: unknown) => onErrorRef.current(error));

    // Register before showing the editable title. A failed create may leave an unknown
    // host owner, but never exposes an unprotected draft.
    void beginPendingFavorItem(next.id).then((lease) => {
      if (generation !== generationRef.current) {
        void lease.release().catch((error: unknown) => onErrorRef.current(error));
        return;
      }
      leaseRef.current = lease;
      setTarget(next);
      setTitle(next.title);
    }).catch((error: unknown) => onErrorRef.current(error));
  }, []);

  const submit = useCallback((): void => {
    const lease = leaseRef.current;
    if (!target || !lease || busyRef.current) return;
    const nextTitle = title.trim();
    if (!nextTitle || nextTitle === target.title) {
      close();
      return;
    }

    busyRef.current = true;
    setBusy(true);
    void (async () => {
      try {
        const current = await clipApi.getFavorite(target.id);
        if (current.title !== target.title)
          throw new Error("收藏项已在其他窗口更改，请重新打开后再试。");
        await lease.write(() => clipApi.updateFavorite(target.id, {
          title: nextTitle, expectedRevision: current.revision
        }));
        await lease.release();
        if (leaseRef.current === lease) {
          leaseRef.current = null;
          setTarget(null);
          setTitle("");
        }
        await onChangedRef.current();
      } catch (error) {
        onErrorRef.current(error);
      } finally {
        busyRef.current = false;
        setBusy(false);
      }
    })();
  }, [close, target, title]);

  return { target, title, setTitle, busy, open, close, submit };
}

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { localApiPortSyncedEventName, rewriteLoopbackApiUrl } from "./localBackendEndpoint";
import { useLocalApiPort } from "./useLocalApiPort";

/** One remount after a transient 404 (stale loopback port); then stop to avoid list flicker. */
const defaultMaxImageLoadRetries = 1;

export function useRetryableImageSrc(
  imageSrc: string,
  maxRetries = defaultMaxImageLoadRetries
): {
  resolvedSrc: string;
  loadFailed: boolean;
  onImageError: () => void;
} {
  const loopbackPort = useLocalApiPort();
  const [loadAttempt, setLoadAttempt] = useState(0);
  const [loadFailed, setLoadFailed] = useState(false);
  const loadAttemptRef = useRef(0);
  loadAttemptRef.current = loadAttempt;

  useEffect(() => {
    setLoadAttempt(0);
    setLoadFailed(false);
  }, [imageSrc]);

  useEffect(() => {
    const onPortSynced = (): void => {
      setLoadFailed(false);
      setLoadAttempt((attempt) => attempt + 1);
    };
    window.addEventListener(localApiPortSyncedEventName, onPortSynced);
    return () => window.removeEventListener(localApiPortSyncedEventName, onPortSynced);
  }, []);

  const resolvedSrc = useMemo(() => {
    const rewritten = rewriteLoopbackApiUrl(imageSrc, loopbackPort);
    if (loadAttempt === 0) {
      return rewritten;
    }
    const separator = rewritten.includes("?") ? "&" : "?";
    return `${rewritten}${separator}retry=${loadAttempt}`;
  }, [imageSrc, loadAttempt, loopbackPort]);

  const onImageError = useCallback((): void => {
    if (loadAttemptRef.current >= maxRetries) {
      setLoadFailed(true);
      return;
    }
    setLoadAttempt((attempt) => attempt + 1);
  }, [maxRetries]);

  return { resolvedSrc, loadFailed, onImageError };
}

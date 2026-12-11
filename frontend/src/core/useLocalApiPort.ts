import { useSyncExternalStore } from "react";
import { getLocalApiPortForProduction, subscribeLocalApiPortChanges } from "./localBackendEndpoint";

/** Reactive loopback API port for image/icon URLs that bypass the WebView bridge. */
export function useLocalApiPort(): number {
  return useSyncExternalStore(
    subscribeLocalApiPortChanges,
    getLocalApiPortForProduction,
    getLocalApiPortForProduction
  );
}

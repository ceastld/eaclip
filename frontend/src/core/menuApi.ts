import { getApiBase } from "./localBackendEndpoint";
import { getExecutionSourceHandle } from "./clipHostExecutionContext";
import type {
  SuperMenuInvokeResult,
  SuperMenuNodePage,
  SuperMenuSessionSnapshot
} from "../ui/superMenuTypes";

async function menuRequest<T>(path: string, init?: RequestInit): Promise<T> {
  const headers: Record<string, string> = {
    Accept: "application/json",
    "Content-Type": "application/json; charset=utf-8",
    ...(init?.headers as Record<string, string> | undefined)
  };

  const response = await fetch(`${getApiBase()}${path}`, {
    ...init,
    headers
  });

  if (!response.ok) {
    const text = await response.text();
    let message = text?.trim() || `HTTP ${response.status}`;
    try {
      const j = JSON.parse(text) as { message?: string; error?: string };
      message = j.message || j.error || message;
    } catch {
      // use raw
    }
    throw new Error(message);
  }

  if (response.status === 204) {
    return undefined as T;
  }

  const text = await response.text();
  if (!text?.trim()) {
    return undefined as T;
  }

  return JSON.parse(text) as T;
}

/** C# `ClipHostMenuWindow` sets `SourceWindowHandle` to the menu host HWND. */
function attachSourceWindowHandle<T extends { sourceWindowHandle?: number }>(body: T): T {
  if (body.sourceWindowHandle != null) {
    return body;
  }
  const source = getExecutionSourceHandle();
  if (source == null || source === 0) {
    return body;
  }
  return { ...body, sourceWindowHandle: source };
}

export type MenuCreateSessionBody = {
  action?: string;
  files?: string;
  sourceWindowHandle?: number;
  targetWindowHandle?: number;
};

export type MenuNodesBody = {
  cursor?: string;
  sourceWindowHandle?: number;
  targetWindowHandle?: number;
};

export type MenuSetValueBody = {
  value: number;
  sourceWindowHandle?: number;
  targetWindowHandle?: number;
};

export const menuApi = {
  createSession(body?: MenuCreateSessionBody): Promise<SuperMenuSessionSnapshot> {
    return menuRequest<SuperMenuSessionSnapshot>("/menu/sessions", {
      method: "POST",
      body: JSON.stringify(attachSourceWindowHandle(body ?? { action: "super" }))
    });
  },

  getChildren(
    sessionId: string,
    nodeId: string,
    body?: MenuNodesBody
  ): Promise<SuperMenuNodePage> {
    return menuRequest<SuperMenuNodePage>(
      `/menu/sessions/${encodeURIComponent(sessionId)}/nodes/${encodeURIComponent(nodeId)}/children`,
      { method: "POST", body: JSON.stringify(attachSourceWindowHandle(body ?? {})) }
    );
  },

  getContextMenu(
    sessionId: string,
    nodeId: string,
    body?: MenuNodesBody
  ): Promise<SuperMenuNodePage> {
    return menuRequest<SuperMenuNodePage>(
      `/menu/sessions/${encodeURIComponent(sessionId)}/nodes/${encodeURIComponent(nodeId)}/context-menu`,
      { method: "POST", body: JSON.stringify(attachSourceWindowHandle(body ?? {})) }
    );
  },

  invoke(
    sessionId: string,
    nodeId: string,
    body?: MenuNodesBody
  ): Promise<SuperMenuInvokeResult> {
    return menuRequest<SuperMenuInvokeResult>(
      `/menu/sessions/${encodeURIComponent(sessionId)}/nodes/${encodeURIComponent(nodeId)}/invoke`,
      { method: "POST", body: JSON.stringify(attachSourceWindowHandle(body ?? {})) }
    );
  },

  setValue(
    sessionId: string,
    nodeId: string,
    body: MenuSetValueBody
  ): Promise<SuperMenuInvokeResult> {
    return menuRequest<SuperMenuInvokeResult>(
      `/menu/sessions/${encodeURIComponent(sessionId)}/nodes/${encodeURIComponent(nodeId)}/value`,
      { method: "POST", body: JSON.stringify(attachSourceWindowHandle(body)) }
    );
  },

  /** Window preview JPEG; host may serve last cached frame when minimized. */
  windowThumbnailUrl(hwnd: number, maxWidth = 360): string {
    const base = getApiBase();
    return `${base}/menu/window-thumbnail?hwnd=${encodeURIComponent(String(hwnd))}&w=${encodeURIComponent(String(maxWidth))}`;
  },

  closeSession(sessionId: string): Promise<void> {
    return menuRequest<void>(`/menu/sessions/${encodeURIComponent(sessionId)}`, {
      method: "DELETE"
    });
  }
};

import { getApiBase } from "./localBackendEndpoint";

/** Fire-and-forget CEA verb line on the ClipHost UI thread (e.g. `menu super`). */
export async function executeClipHostVerb(line: string): Promise<void> {
  const trimmed = line.trim();
  if (!trimmed) {
    return;
  }

  const url = `${getApiBase()}/host/verb`;
  try {
    const res = await fetch(url, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ line: trimmed })
    });
    if (!res.ok) {
      console.warn(`clipHost verb failed (${res.status}): ${trimmed}`);
    }
  } catch (error) {
    console.warn(`clipHost verb unreachable: ${trimmed}`, error);
  }
}

import { useEffect, useReducer } from "react";
import type { ClipItemDto } from "../core/apiClient";

type Props = {
  item: Pick<ClipItemDto, "createTime" | "lastAccess">;
  fixtureNow?: number;
};

export function ClipHistoryMarker({ item, fixtureNow }: Props) {
  const created = Date.parse(item.createTime);
  const used = item.lastAccess ? Date.parse(item.lastAccess) : NaN;
  const expires = (used > created ? used : created) + 10 * 60_000;
  const [, refresh] = useReducer((n: number) => n + 1, 0);

  useEffect(() => {
    const delay = expires - Date.now();
    if (fixtureNow != null || !(delay > 0)) return;
    const timer = window.setTimeout(refresh, delay);
    return () => window.clearTimeout(timer);
  }, [expires, fixtureNow]);

  if (!((fixtureNow ?? Date.now()) < expires)) return null;
  return <span aria-hidden="true" className="clip-history-marker"
    style={{ backgroundColor: used > created ? "#00ceff" : "#ff0000" }} />;
}

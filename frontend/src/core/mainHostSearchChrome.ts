const MAIN_HOST_SEARCH_EVENT = "main-host-search-change";

let searchQuery = "";

type MainHostSearchListener = (query: string) => void;

const listeners = new Set<MainHostSearchListener>();

function emitSearch(): void {
  window.dispatchEvent(new CustomEvent(MAIN_HOST_SEARCH_EVENT, { detail: searchQuery }));
  for (const listener of listeners) {
    listener(searchQuery);
  }
}

export function getMainHostSearchQuery(): string {
  return searchQuery;
}

export function setMainHostSearchQuery(query: string): void {
  const next = query;
  if (searchQuery === next) {
    return;
  }
  searchQuery = next;
  emitSearch();
}

export function clearMainHostSearchQuery(): void {
  if (!searchQuery) {
    return;
  }
  searchQuery = "";
  emitSearch();
}

export function subscribeMainHostSearchQuery(listener: MainHostSearchListener): () => void {
  listeners.add(listener);
  listener(searchQuery);
  return () => {
    listeners.delete(listener);
  };
}

import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent
} from "react";
import {
  commandDocCatalogItems,
  type DocCommandExampleSection,
  type DocCommandItem
} from "../docs/commandsCatalogData";
import { copyTextToClipboard } from "../core/copyTextToClipboard";

function matchesFilter(item: DocCommandItem, query: string): boolean {
  if (!query) {
    return true;
  }
  const q = query.toLowerCase();
  if (
    item.command.toLowerCase().includes(q) ||
    item.label.toLowerCase().includes(q) ||
    (item.description ?? "").toLowerCase().includes(q)
  ) {
    return true;
  }
  for (const sec of item.exampleSections ?? []) {
    if ((sec.title ?? "").toLowerCase().includes(q)) {
      return true;
    }
    for (const row of sec.rows ?? []) {
      if (row.line.toLowerCase().includes(q) || row.hint.toLowerCase().includes(q)) {
        return true;
      }
    }
  }
  return false;
}

function DocCommandExampleTables({ sections, copy }: { sections: DocCommandExampleSection[]; copy: typeof copyTextToClipboard }): JSX.Element {
  const [copiedRowId, setCopiedRowId] = useState<string | null>(null);
  const clearCopiedTimerRef = useRef<number | null>(null);

  useEffect(
    () => () => {
      if (clearCopiedTimerRef.current !== null) {
        window.clearTimeout(clearCopiedTimerRef.current);
      }
    },
    []
  );

  const onCopyLine = useCallback(async (rowId: string, line: string) => {
    const ok = await copy(line);
    if (!ok) {
      return;
    }
    setCopiedRowId(rowId);
    if (clearCopiedTimerRef.current !== null) {
      window.clearTimeout(clearCopiedTimerRef.current);
    }
    clearCopiedTimerRef.current = window.setTimeout(() => {
      setCopiedRowId(null);
      clearCopiedTimerRef.current = null;
    }, 2000);
  }, [copy]);

  return (
    <div className="doc-command-example-tables">
      {sections.map((sec, si) => (
        <div key={si} className="doc-command-example-section">
          {sec.title ? <h4 className="doc-command-example-heading">{sec.title}</h4> : null}
          <ul
            className="doc-command-example-listbox"
            aria-label={sec.title ? `${sec.title}示例` : "命令示例"}
          >
            {(sec.rows ?? []).map((row, ri) => {
              const rowId = `ex-${si}-${ri}`;
              const copied = copiedRowId === rowId;
              return (
                <li key={rowId} className="doc-command-example-item">
                  <div className="doc-command-example-item-main">
                    <code className="doc-command-example-line">{row.line}</code>
                    <div className="doc-command-example-hint">{row.hint}</div>
                  </div>
                  <button
                    type="button"
                    className="doc-command-example-copy"
                    onClick={() => void onCopyLine(rowId, row.line)}
                    aria-label={`复制命令：${row.line}`}
                  >
                    {copied ? "已复制" : "复制"}
                  </button>
                </li>
              );
            })}
          </ul>
        </div>
      ))}
    </div>
  );
}

export function DocCommandCatalog({ copy = copyTextToClipboard }: { copy?: typeof copyTextToClipboard } = {}): JSX.Element {
  const [filter, setFilter] = useState("");
  const [selectedCommand, setSelectedCommand] = useState<string | null>(
    () => commandDocCatalogItems[0]?.command ?? null
  );

  const filtered = useMemo(
    () => commandDocCatalogItems.filter((it) => matchesFilter(it, filter.trim())),
    [filter]
  );

  const effectiveSelected =
    filtered.find((it) => it.command === selectedCommand) ?? filtered[0] ?? null;

  const onTabsKeyDown = useCallback(
    (e: KeyboardEvent<HTMLDivElement>) => {
      if (e.key !== "ArrowRight" && e.key !== "ArrowLeft") {
        return;
      }
      if (filtered.length === 0) {
        return;
      }
      e.preventDefault();
      const active = effectiveSelected?.command ?? filtered[0]!.command;
      const idx = Math.max(
        0,
        filtered.findIndex((it) => it.command === active)
      );
      const next =
        e.key === "ArrowRight"
          ? filtered[(idx + 1) % filtered.length]!
          : filtered[(idx - 1 + filtered.length) % filtered.length]!;
      setSelectedCommand(next.command);
      window.setTimeout(() => {
        document.getElementById(`doc-cmd-tab-${next.command}`)?.focus({ preventScroll: true });
      }, 0);
    },
    [filtered, effectiveSelected?.command]
  );

  return (
    <div className="doc-command-catalog">
      <div className="doc-command-catalog-toolbar">
        <input
          type="search"
          className="filterbox-input doc-command-catalog-filter"
          placeholder="搜索命令、名称或说明…"
          aria-label="筛选命令"
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
          autoComplete="off"
          spellCheck={false}
        />
      </div>
      {filtered.length === 0 ? (
        <p className="doc-command-catalog-muted">无匹配命令。</p>
      ) : (
        <>
          <div
            className="doc-command-tabs"
            role="tablist"
            aria-label="命令"
            onKeyDown={onTabsKeyDown}
          >
            {filtered.map((it) => {
              const isActive = it.command === effectiveSelected?.command;
              const tabId = `doc-cmd-tab-${it.command}`;
              const panelId = `doc-cmd-panel-${it.command}`;
              return (
                <button
                  key={it.command}
                  type="button"
                  role="tab"
                  id={tabId}
                  className={`doc-command-tab${isActive ? " is-active" : ""}`}
                  aria-selected={isActive}
                  aria-controls={panelId}
                  tabIndex={isActive ? 0 : -1}
                  onClick={() => setSelectedCommand(it.command)}
                >
                  {it.label}
                </button>
              );
            })}
          </div>
          {effectiveSelected && (
            <div
              className="doc-command-detail"
              role="tabpanel"
              id={`doc-cmd-panel-${effectiveSelected.command}`}
              aria-labelledby={`doc-cmd-tab-${effectiveSelected.command}`}
            >
              <div className="doc-command-detail-head">
                <span className="doc-command-detail-label">{effectiveSelected.label}</span>
                <code>{effectiveSelected.command}</code>
              </div>
              {effectiveSelected.description ? <p>{effectiveSelected.description}</p> : null}
              {effectiveSelected.exampleSections && effectiveSelected.exampleSections.length > 0 ? (
                <DocCommandExampleTables copy={copy} sections={effectiveSelected.exampleSections} />
              ) : null}
            </div>
          )}
        </>
      )}
    </div>
  );
}

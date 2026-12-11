import type { ReactNode } from "react";

/**
 * Returns a string safe to use as CSS `background-color` for the swatch, or null if we should not paint.
 */
export function cssBackgroundForInlineSwatch(token: string): string | null {
  const t = token.trim();
  if (/^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$/.test(t)) {
    return t;
  }
  if (/^rgba?\(/i.test(t) && t.endsWith(")")) {
    return t;
  }
  if (/^hsla?\(/i.test(t) && t.endsWith(")")) {
    return t;
  }
  return null;
}

/**
 * Renders plain text with a square swatch immediately left of recognized color tokens.
 */
export function renderTextWithInlineColorSwatches(text: string, keyPrefix: string): ReactNode[] {
  if (!text) {
    return [];
  }

  const nodes: ReactNode[] = [];
  let last = 0;
  let k = 0;
  const re = /(#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})\b|rgba?\([^)]*\)|hsla?\([^)]*\))/gi;
  let m: RegExpExecArray | null;

  while ((m = re.exec(text)) !== null) {
    const token = m[0];
    const start = m.index;
    if (start > last) {
      nodes.push(<span key={`${keyPrefix}_p_${k++}`}>{text.slice(last, start)}</span>);
    }
    const bg = cssBackgroundForInlineSwatch(token);
    if (bg) {
      nodes.push(
        <span key={`${keyPrefix}_sw_${k++}`} className="inline-color-token" title={token}>
          <span className="inline-color-swatch" style={{ backgroundColor: bg }} aria-hidden />
          <span className="inline-color-value">{token}</span>
        </span>
      );
    } else {
      nodes.push(<span key={`${keyPrefix}_tx_${k++}`}>{token}</span>);
    }
    last = start + token.length;
  }

  if (last < text.length) {
    nodes.push(<span key={`${keyPrefix}_p_${k++}`}>{text.slice(last)}</span>);
  }

  if (nodes.length === 0) {
    return [<span key={`${keyPrefix}_all`}>{text}</span>];
  }

  return nodes;
}

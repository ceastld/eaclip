/** A view of CF_HTML for an editor; never use this projection as stored content. */
export function clipboardHtmlEditorValue(raw: string): string {
  if (!/^\s*\uFEFF?\s*Version:/i.test(raw)) return raw;
  // Applications sometimes publish stale byte offsets. Markers avoid cutting
  // the leading '<' from a table. Do not trim whitespace inside the fragment.
  const start = /<!--\s*StartFragment\s*-->/i.exec(raw);
  if (start) {
    const contentStart = start.index + start[0].length;
    const end = /<!--\s*EndFragment\s*-->/i.exec(raw.slice(contentStart));
    if (end) return raw.slice(contentStart, contentStart + end.index);
  }
  const header = raw.slice(0, 16384).split("<", 1)[0];
  const bytes = new TextEncoder().encode(raw);
  for (const pair of [["StartFragment", "EndFragment"], ["StartHTML", "EndHTML"]]) {
    const begin = new RegExp(`^${pair[0]}:[ \\t]*(\\d+)[ \\t]*\\r?$`, "mi").exec(header);
    const end = new RegExp(`^${pair[1]}:[ \\t]*(\\d+)[ \\t]*\\r?$`, "mi").exec(header);
    if (!begin || !end) continue;
    const from = Number(begin[1]);
    const to = Number(end[1]);
    if (!Number.isSafeInteger(from) || !Number.isSafeInteger(to) || from < 0 || to <= from || to > bytes.length) continue;
    try { return new TextDecoder("utf-8", { fatal: true }).decode(bytes.slice(from, to)); }
    catch { /* A partial Unicode code point cannot form an editor projection. */ }
  }
  const document = raw.search(/<(?:!doctype\s|html\b|body\b)/i);
  return document >= 0 ? raw.slice(document) : "";
}

export function acceptHtmlEditorChange(source: string, disabled?: boolean): boolean {
  // Quill reports its own initialization and schema conversion as 'api'. It
  // cannot round-trip Word/WPS tables, CSS or namespaces without losing data.
  return source === "user" && !disabled;
}

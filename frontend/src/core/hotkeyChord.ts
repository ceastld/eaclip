/**
 * Hotkey chord format shared with BetterClip.Core.Hotkey.GlobalHotkeyChord.
 * Storage uses WPF Key names (e.g. Ctrl+Oem3); display uses friendly labels (Ctrl+`).
 */

const KEY_ALIASES: Record<string, string> = {
  "`": "Oem3",
  Backquote: "Oem3",
  Minus: "OemMinus",
  Equal: "OemPlus",
  BracketLeft: "OemOpenBrackets",
  BracketRight: "OemCloseBrackets",
  Backslash: "OemPipe",
  Semicolon: "OemSemicolon",
  Quote: "OemQuotes",
  Comma: "OemComma",
  Period: "OemPeriod",
  Slash: "OemQuestion",
  Space: "Space",
  Enter: "Enter",
  Return: "Enter",
  Escape: "Escape",
  Esc: "Escape",
  Tab: "Tab",
  Backspace: "Back",
  Delete: "Delete",
  Del: "Delete",
  Insert: "Insert",
  Ins: "Insert",
  Home: "Home",
  End: "End",
  PageUp: "PageUp",
  PageDown: "PageDown",
  ArrowUp: "Up",
  ArrowDown: "Down",
  ArrowLeft: "Left",
  ArrowRight: "Right"
};

const KEY_DISPLAY: Record<string, string> = {
  Oem3: "`",
  OemMinus: "-",
  OemPlus: "=",
  OemOpenBrackets: "[",
  OemCloseBrackets: "]",
  OemPipe: "\\",
  OemSemicolon: ";",
  OemQuotes: "'",
  OemComma: ",",
  OemPeriod: ".",
  OemQuestion: "/",
  Space: "Space"
};

function parseModifierToken(token: string): string | null {
  switch (token.trim().toLowerCase()) {
    case "ctrl":
    case "control":
      return "Ctrl";
    case "alt":
      return "Alt";
    case "shift":
      return "Shift";
    case "win":
    case "windows":
    case "meta":
    case "cmd":
      return "Win";
    default:
      return null;
  }
}

function parseKeyToken(token: string): string | null {
  const trimmed = token.trim();
  if (!trimmed) {
    return null;
  }

  if (KEY_ALIASES[trimmed]) {
    return KEY_ALIASES[trimmed];
  }

  if (trimmed.length === 1) {
    if (/[a-z]/i.test(trimmed)) {
      return trimmed.toUpperCase();
    }
    if (/\d/.test(trimmed)) {
      return `D${trimmed}`;
    }
  }

  if (/^f\d{1,2}$/i.test(trimmed)) {
    return trimmed.toUpperCase();
  }

  if (/^d\d$/i.test(trimmed)) {
    return trimmed.toUpperCase();
  }

  return trimmed;
}

function domCodeToWpfKey(code: string): string | null {
  const trimmed = code.trim();
  if (!trimmed) {
    return null;
  }

  if (/^Key[A-Z]$/i.test(trimmed)) {
    return trimmed.slice(3).toUpperCase();
  }

  if (/^Digit\d$/i.test(trimmed)) {
    return `D${trimmed.slice(5)}`;
  }

  if (/^Numpad\d$/i.test(trimmed)) {
    return `NumPad${trimmed.slice(6)}`;
  }

  if (KEY_ALIASES[trimmed]) {
    return KEY_ALIASES[trimmed];
  }

  if (/^F\d{1,2}$/i.test(trimmed)) {
    return trimmed.toUpperCase();
  }

  return null;
}

export function parseHotkeyChord(chord: string | null | undefined): { modifiers: string[]; key: string } | null {
  const raw = String(chord ?? "").trim();
  if (!raw) {
    return null;
  }

  const tokens = raw.split("+").map((t) => t.trim()).filter(Boolean);
  if (tokens.length === 0) {
    return null;
  }

  const modifiers: string[] = [];
  for (let i = 0; i < tokens.length - 1; i += 1) {
    const mod = parseModifierToken(tokens[i] ?? "");
    if (!mod) {
      return null;
    }
    modifiers.push(mod);
  }

  const key = parseKeyToken(tokens[tokens.length - 1] ?? "");
  if (!key) {
    return null;
  }

  return { modifiers, key };
}

export function normalizeHotkeyChord(chord: string | null | undefined): string {
  const parsed = parseHotkeyChord(chord);
  if (!parsed) {
    return "";
  }

  const order = ["Ctrl", "Alt", "Shift", "Win"];
  const mods = order.filter((m) => parsed.modifiers.includes(m));
  return [...mods, parsed.key].join("+");
}

export function formatHotkeyDisplay(chord: string | null | undefined): string {
  const parsed = parseHotkeyChord(chord);
  if (!parsed) {
    return "";
  }

  const order = ["Ctrl", "Alt", "Shift", "Win"];
  const mods = order.filter((m) => parsed.modifiers.includes(m));
  let keyLabel = KEY_DISPLAY[parsed.key] ?? parsed.key;
  if (keyLabel.startsWith("D") && keyLabel.length === 2 && /\d/.test(keyLabel[1] ?? "")) {
    keyLabel = keyLabel[1] ?? keyLabel;
  }

  return [...mods, keyLabel].join("+");
}

function domKeyToWpfKey(e: KeyboardEvent): string | null {
  const byCode = domCodeToWpfKey(String(e.code ?? ""));
  if (byCode) {
    return byCode;
  }

  const key = e.key;
  if (key === "Control" || key === "Shift" || key === "Alt" || key === "Meta") {
    return null;
  }

  if (KEY_ALIASES[key]) {
    return KEY_ALIASES[key];
  }

  if (key.length === 1) {
    if (/[a-z]/i.test(key)) {
      return key.toUpperCase();
    }
    if (/\d/.test(key)) {
      return `D${key}`;
    }
  }

  if (/^f\d{1,2}$/i.test(key)) {
    return key.toUpperCase();
  }

  if (key.startsWith("Arrow")) {
    return KEY_ALIASES[key] ?? null;
  }

  return KEY_ALIASES[key] ?? key;
}

/** Build a canonical chord from a keydown event; returns null for modifier-only presses. */
export function hotkeyFromKeyboardEvent(e: KeyboardEvent): string | null {
  const key = domKeyToWpfKey(e);
  if (!key) {
    return null;
  }

  const parts: string[] = [];
  if (e.ctrlKey) {
    parts.push("Ctrl");
  }
  if (e.altKey) {
    parts.push("Alt");
  }
  if (e.shiftKey) {
    parts.push("Shift");
  }
  if (e.metaKey) {
    parts.push("Win");
  }
  parts.push(key);
  return normalizeHotkeyChord(parts.join("+"));
}

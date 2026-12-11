/** Kinds that share the clipboard "文本" family (plain, HTML fragment, QQ rich). */
export function isTextLikeClipKind(kind: string): boolean {
  return kind === "TextClipItem" || kind === "HtmlClipItem" || kind === "QQRichTextItem";
}

export function isStepClipKind(kind: string): boolean {
  return kind === "StepClipItem";
}

/** Short label for list row / sidebar badge (matches category tab "文本"). */
export function getClipKindDisplayLabel(kind: string): string {
  if (kind === "QQRichTextItem") {
    return "IM图文";
  }
  if (isTextLikeClipKind(kind)) {
    return "文本";
  }
  if (kind === "ImageClipItem") {
    return "图片";
  }
  if (kind === "FileClipItem") {
    return "文件";
  }
  if (isStepClipKind(kind)) {
    return "步骤";
  }
  return "其他";
}

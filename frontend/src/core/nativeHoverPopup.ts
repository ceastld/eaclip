import { useEffect, useState } from "react";

type Popup = {
  showImage: (target: HTMLElement, src: string, meta: string | undefined, onError: () => void) => (force?: boolean) => void;
  showText: (target: HTMLElement, text: string, onError: () => void) => (force?: boolean) => void;
};

/** Rust supplies this capability; browser and C# hosts retain their DOM fallback. */
export function useNativeHoverPopup(
  open: boolean, target: HTMLElement | null, content: string, meta: string | undefined, image: boolean
): boolean {
  const popup = (window as unknown as { __clipHostHoverPopup?: Popup }).__clipHostHoverPopup;
  const [failedContent, setFailedContent] = useState<string | null>(null);
  const native = popup != null && failedContent !== content;
  useEffect(() => {
    if (!native || !open || !target?.isConnected || !content) return;
    let current = true;
    const fail = (): void => { if (current) setFailedContent(content); };
    const leave = image ? popup!.showImage(target, content, meta, fail) : popup!.showText(target, content, fail);
    const hide = (): void => leave(true);
    window.addEventListener("scroll", hide, true);
    window.addEventListener("resize", hide);
    return () => {
      current = false;
      leave(!target.isConnected);
      window.removeEventListener("scroll", hide, true);
      window.removeEventListener("resize", hide);
    };
  }, [native, open, target, content, meta, image, popup]);
  return native;
}

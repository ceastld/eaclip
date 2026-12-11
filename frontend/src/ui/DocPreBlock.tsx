import { useCallback, useRef, useState, type ComponentPropsWithoutRef } from "react";
import { copyTextToClipboard } from "../core/copyTextToClipboard";

function CopyIcon(): JSX.Element {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      width="16"
      height="16"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden
    >
      <rect width="14" height="14" x="8" y="8" rx="2" ry="2" />
      <path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2" />
    </svg>
  );
}

export function DocPreBlock({ children, ...rest }: ComponentPropsWithoutRef<"pre">): JSX.Element {
  const preRef = useRef<HTMLPreElement>(null);
  const [copied, setCopied] = useState(false);

  const handleCopy = useCallback(async () => {
    const el = preRef.current;
    if (!el) {
      return;
    }
    const text = el.innerText?.replace(/\r\n/g, "\n").trim() ?? "";
    const ok = await copyTextToClipboard(text);
    if (ok) {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    }
  }, []);

  return (
    <div className="doc-pre-wrap">
      <button
        type="button"
        className="doc-pre-copy"
        onClick={() => void handleCopy()}
        aria-label={copied ? "已复制" : "复制代码"}
        title={copied ? "已复制" : "复制"}
      >
        <CopyIcon />
      </button>
      <pre ref={preRef} {...rest}>
        {children}
      </pre>
    </div>
  );
}

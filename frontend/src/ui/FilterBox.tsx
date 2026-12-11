import { useEffect, useState } from "react";
import type { ChangeEvent, CompositionEvent, Ref } from "react";

type FilterBoxProps = {
  value: string;
  onValueChange: (value: string) => void;
  placeholder?: string;
  /** Shown on hover; useful when placeholder is long and truncated. */
  title?: string;
  className?: string;
  inputRef?: Ref<HTMLInputElement>;
  clearOnDoubleClick?: boolean;
};

export function FilterBox({
  value,
  onValueChange,
  placeholder,
  title,
  className,
  inputRef,
  clearOnDoubleClick = true
}: FilterBoxProps): JSX.Element {
  const [draft, setDraft] = useState(value);
  const [isComposing, setIsComposing] = useState(false);

  useEffect(() => {
    if (!isComposing) {
      setDraft(value);
    }
  }, [value, isComposing]);

  function handleChange(event: ChangeEvent<HTMLInputElement>): void {
    const next = event.target.value;
    setDraft(next);
    if (!isComposing) {
      onValueChange(next);
    }
  }

  function handleCompositionStart(): void {
    setIsComposing(true);
  }

  function handleCompositionEnd(event: CompositionEvent<HTMLInputElement>): void {
    const next = event.currentTarget.value;
    setIsComposing(false);
    setDraft(next);
    onValueChange(next);
  }

  return (
    <input
      ref={inputRef}
      type="text"
      className={["filterbox-input", className].filter(Boolean).join(" ")}
      value={draft}
      onChange={handleChange}
      onCompositionStart={handleCompositionStart}
      onCompositionEnd={handleCompositionEnd}
      onDoubleClick={() => {
        if (!clearOnDoubleClick) {
          return;
        }

        setDraft("");
        onValueChange("");
      }}
      placeholder={placeholder}
      title={title}
    />
  );
}

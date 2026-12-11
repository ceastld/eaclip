import { useCallback, type ReactNode } from "react";
import { clipApi } from "../core/apiClient";

type NoteProps = {
  title?: string;
  children: ReactNode;
};

export function Note({ title = "提示", children }: NoteProps): JSX.Element {
  return (
    <section className="doc-note">
      <div className="doc-note-title">{title}</div>
      <div className="doc-note-body">{children}</div>
    </section>
  );
}

type DocNoteRowProps = {
  label: string;
  children: ReactNode;
};

/** Compact label/value rows inside a doc Note (e.g. contact info). */
export function DocNoteRows({ children }: { children: ReactNode }): JSX.Element {
  return <dl className="doc-note-rows">{children}</dl>;
}

export function DocNoteRow({ label, children }: DocNoteRowProps): JSX.Element {
  return (
    <>
      <dt className="doc-note-row-label">{label}</dt>
      <dd className="doc-note-row-value">{children}</dd>
    </>
  );
}

type CommandCardProps = {
  label: string;
  command: string;
  description?: string;
};

export function CommandCard({ label, command, description }: CommandCardProps): JSX.Element {
  return (
    <article className="doc-command-card">
      <div className="doc-command-title">{label}</div>
      <code>{command}</code>
      {!!description && <p>{description}</p>}
    </article>
  );
}

type ExternalLinkProps = {
  href: string;
  children: ReactNode;
};

export function ExternalLink({ href, children }: ExternalLinkProps): JSX.Element {
  return (
    <a href={href} target="_blank" rel="noreferrer">
      {children}
    </a>
  );
}

type DocShellUriLinkProps = {
  href: string;
  children: ReactNode;
};

/** Opens mailto/http(s) through ClipHost shell instead of the browser default handler. */
export function DocShellUriLink({ href, children }: DocShellUriLinkProps): JSX.Element {
  const onClick = useCallback(() => {
    void clipApi.openShellUri(href).catch(() => {
      // ClipHost surfaces errors via HTTP; no inline toast in docs yet.
    });
  }, [href]);

  return (
    <button type="button" className="doc-shell-uri-link" onClick={onClick}>
      {children}
    </button>
  );
}

type DocExternalButtonProps = {
  href: string;
  children: ReactNode;
};

export function DocExternalButton({ href, children }: DocExternalButtonProps): JSX.Element {
  return (
    <a className="doc-external-btn" href={href} target="_blank" rel="noreferrer">
      {children}
    </a>
  );
}

type DocExternalActionsProps = {
  children: ReactNode;
  joined?: boolean;
};

export function DocExternalActions({ children, joined = false }: DocExternalActionsProps): JSX.Element {
  const className = joined ? "doc-external-actions doc-external-actions--joined" : "doc-external-actions";
  return <div className={className}>{children}</div>;
}

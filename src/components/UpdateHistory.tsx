import { useMemo } from 'react';
import { renderMarkdown } from '@lambda-house/reader';
import { openExternal } from '../utils/tauri';
import type { Release } from '../utils/changelog';

/**
 * The rendered HTML without anything that loads by itself: a changelog has
 * no pictures, and the tap's copy is text another may have written. The
 * renderer keeps only http(s) images back for consent, so a scheme-relative
 * one would load on an http(s) app origin (Windows)
 */
export function withoutMedia(html: string): string {
  const t = document.createElement('template');
  t.innerHTML = html;
  t.content.querySelectorAll('img, picture, source, video, audio, iframe, object, embed, link, [srcset]').forEach(e => e.remove());
  return t.innerHTML;
}

/**
 * Releases as the changelog has them, newest first, read only. The Markdown
 * goes through the reader's renderer (html off, URLs sanitised); a link
 * opens in the browser on a click, never in this window.
 */
export function UpdateHistory({ releases, running, label = 'Update history' }: { releases: Release[]; running?: string | null; label?: string }) {
  const html = useMemo(() => releases.map(r => ({ r, html: withoutMedia(renderMarkdown(r.body).html) })), [releases]);
  if (!releases.length) return <p className="hs-update-history-empty">Nothing to show.</p>;
  return <div className="hs-update-history" role="region" aria-label={label}
    onClick={e => {
      const a = (e.target as Element).closest?.('a[href]');
      if (!a) return;
      e.preventDefault();
      const href = a.getAttribute('href') ?? '';
      if (/^https?:\/\//i.test(href)) void openExternal(href).catch(() => {});
    }}>
    {html.map(({ r, html }) => <section key={r.version} className="hs-update-history-release" aria-label={`Agent MCR ${r.version}`}>
      <h4>Agent MCR {r.version}{r.date && <small> · {r.date}</small>}{running === r.version && <small className="hs-preview"> This version</small>}</h4>
      <div className="markdown-body" dangerouslySetInnerHTML={{ __html: html }}/>
    </section>)}
  </div>;
}

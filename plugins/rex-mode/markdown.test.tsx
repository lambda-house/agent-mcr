import { describe, expect, it } from 'vitest';
import { renderToStaticMarkup } from 'react-dom/server';
import { Markdown } from './markdown';

const html = (text: string) => renderToStaticMarkup(<Markdown text={text} />);

describe('Markdown (an agent result)', () => {
  it('renders headings, lists, code, quotes and inline marks', () => {
    const out = html('## Done\n- Added **client**\n- 14 `tests` pass\n\n1. one\n2. two\n\n```ts\nconst a = 1;\n```\n> said\n\nSee [docs](https://x.dev) and _this_.');
    expect(out).toContain('<h4>Done</h4>');
    expect(out).toContain('<ul><li>Added <strong>client</strong></li><li>14 <code>tests</code> pass</li></ul>');
    expect(out).toContain('<ol><li>one</li><li>two</li></ol>');
    expect(out).toContain('<pre><code>const a = 1;</code></pre>');
    expect(out).toContain('<blockquote>said</blockquote>');
    expect(out).toContain('<span class="rex-md-link" title="https://x.dev">docs</span>');
    expect(out).toContain('<em>this</em>');
  });

  it('never reads the text as HTML', () => {
    const out = html('<img src=x onerror=alert(1)> **<b>hi</b>**');
    expect(out).not.toContain('<img');
    expect(out).not.toContain('<b>');
    expect(out).toContain('&lt;img');
  });
});

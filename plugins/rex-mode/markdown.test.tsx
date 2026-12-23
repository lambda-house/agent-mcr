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

  it('ends on every line, also on one that only looks like the start of a block', () => {
    expect(html('Run:\n  # install deps\nnpm ci')).toContain('<h3>install deps</h3>');
    // Four spaces in is no heading, and still text
    expect(html('Run:\n    # install deps\nnpm ci')).toBe('<div class="rex-md"><p>Run: # install deps npm ci</p></div>');
    for (const line of ['#', ' #', '# ', '-', '- ', '1.', '1. ', '>', '    >', '\t# x', '```', '  ~~~']) {
      expect(html(`a\n${line}\nb`), JSON.stringify(line)).toContain('a');
    }
  });

  it('reads no emphasis into names and sums', () => {
    const plain = (text: string) => expect(html(text)).toBe(`<div class="rex-md"><p>${text}</p></div>`);
    plain('MAX_RETRY_COUNT and my_module__init__py');
    plain('2*3*4 is 2**3**1 and *.ts or *.tsx');
    plain('größe_über_alles');
    expect(html('_a_ (*b*), **c**s, __d__')).toBe('<div class="rex-md"><p><em>a</em> (<em>b</em>), <strong>c</strong>s, <strong>d</strong></p></div>');
    expect(html('foo**bar**baz')).toBe('<div class="rex-md"><p>foo<strong>bar</strong>baz</p></div>');
    expect(html('これは**太字**です')).toBe('<div class="rex-md"><p>これは<strong>太字</strong>です</p></div>');
    plain('2**n**k and x**n**2');
    expect(html('x*y (*z*) and 2**y (**z**)')).toBe('<div class="rex-md"><p>x*y (<em>z</em>) and 2**y (<strong>z</strong>)</p></div>');
    expect(html('2** and **bold** or ** and _x_')).toBe('<div class="rex-md"><p>2** and <strong>bold</strong> or ** and <em>x</em></p></div>');
    expect(html('snake_case then _this_')).toBe('<div class="rex-md"><p>snake_case then <em>this</em></p></div>');
    plain('a ** b ** c and a __ b __ c');
    plain('2**n**k*');
    // Another name within it: the end mark of the outer one still opens nothing
    plain('2**n__b__c**k and x**');
  });

  it('reads code, links and bold between two names', () => {
    const inner = (text: string) => html(text).replace(/^<div class="rex-md"><p>|<\/p><\/div>$/g, '');
    expect(inner('Renamed snake_case to `other_name` and ran `npm test`.')).toBe('Renamed snake_case to <code>other_name</code> and ran <code>npm test</code>.');
    expect(inner('Set MAX_SIZE in `my_config` first.')).toBe('Set MAX_SIZE in <code>my_config</code> first.');
    expect(inner('my_var is in [foo_bar](x)')).toBe('my_var is in <span class="rex-md-link" title="x">foo_bar</span>');
    expect(inner('my_var then **bold** then other_var')).toBe('my_var then <strong>bold</strong> then other_var');
    expect(inner('2**n**k is foo**bar**')).toBe('2**n**k is foo<strong>bar</strong>');
  });
});

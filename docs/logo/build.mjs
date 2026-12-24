// node build.mjs   Puts cells.ts into index.html, so the page opens with a double click.
import { readFileSync, writeFileSync } from 'node:fs'
import { stripTypeScriptTypes } from 'node:module'

const at = (name) => new URL(name, import.meta.url)
const code = stripTypeScriptTypes(readFileSync(at('cells.ts'), 'utf8')).replace(/^export /gm, '').replace(/[ \t]+$/gm, '')
const page = readFileSync(at('index.html'), 'utf8')
const next = page.replace(/(\/\* cells\.ts, put here[^\n]*\n)[\s\S]*?(\/\* end of cells\.ts \*\/)/, (_, a, b) => a + code + b)
if (!next.includes('function mountCells')) throw new Error('index.html has lost its cells.ts markers')
writeFileSync(at('index.html'), next)

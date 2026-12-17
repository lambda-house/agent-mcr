const m = globalThis.__MCR_HOST__?.reactJsxRuntime;
if (!m) throw new Error('Agent MCR plugin host is not initialized (react/jsx-runtime)');
const d = m.default ?? m;
export default d;
export const { Fragment, jsx, jsxs } = d;

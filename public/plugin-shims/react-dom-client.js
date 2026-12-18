const m = globalThis.__MCR_HOST__?.reactDomClient;
if (!m) throw new Error('Agent MCR plugin host is not initialized (react-dom/client)');
const d = m.default ?? m;
export default d;
export const { createRoot, hydrateRoot, version } = d;

const m = globalThis.__MCR_HOST__?.reactDom;
if (!m) throw new Error('Agent MCR plugin host is not initialized (react-dom)');
const d = m.default ?? m;
export default d;
export const {
  __DOM_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE,
  browser,
  createPortal,
  flushSync,
  preconnect,
  prefetchDNS,
  preinit,
  preinitModule,
  preload,
  preloadModule,
  requestFormReset,
  unstable_batchedUpdates,
  useFormState,
  useFormStatus,
  version,
} = d;

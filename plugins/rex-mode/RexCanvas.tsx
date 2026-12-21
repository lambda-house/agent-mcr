import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Maximize2, Minus, Plus, X } from 'lucide-react';
import {
  closeWindow,
  fitViewport,
  focusWindow,
  MAX_WINDOW_H,
  MAX_WINDOW_W,
  MIN_WINDOW_H,
  MIN_WINDOW_W,
  moveWindow,
  resizeWindow,
  setViewport,
  zoomViewportAt,
  type CanvasSize,
  type CanvasState,
  type CanvasWindow,
} from './canvasModel';

export interface CanvasWindowChrome {
  title: string;
  heading: React.ReactNode;
  actions?: React.ReactNode;
}

export interface RexCanvasProps {
  state: CanvasState;
  onState: (update: (prev: CanvasState) => CanvasState) => void;
  chrome: (win: CanvasWindow) => CanvasWindowChrome;
  renderBody: (win: CanvasWindow, focused: boolean) => React.ReactNode;
  empty?: React.ReactNode;
  fitRequest?: number;
  /** Content drawn in the canvas world beside the windows (it pans and zooms with them). */
  extras?: React.ReactNode;
  /** Rects of the extras for a given set of windows, so fitting the view keeps them in sight. */
  extrasBounds?: (windows: CanvasWindow[]) => Array<Pick<CanvasWindow, 'x' | 'y' | 'w' | 'h'>>;
  onSize?: (size: CanvasSize) => void;
  /**
   * The surface under the windows (the Spatial Grid). It owns pointer and wheel gestures on the
   * empty canvas: the canvas no longer pans then, and windows keep their own drag and resize.
   */
  base?: React.ReactNode;
  /** Closes a window (with its transition); without it the close button removes the window at once */
  onClose?: (id: string) => void;
}

/** A view that throws stays inside its window: the shell, the grid and other windows keep working. */
class WindowBoundary extends React.Component<{ children: React.ReactNode }, { error: Error | null }> {
  state: { error: Error | null } = { error: null };
  static getDerivedStateFromError(error: Error) {
    return { error };
  }
  componentDidCatch(error: Error) {
    console.error('[rex-mode] a window failed to render', error);
  }
  render() {
    if (!this.state.error) return this.props.children;
    return (
      <div className="rex-window-missing" role="alert">
        <p>This view failed to show: {this.state.error.message || String(this.state.error)}</p>
        <button type="button" className="rex-launch-btn" onClick={() => this.setState({ error: null })}>
          Try again
        </button>
      </div>
    );
  }
}

function capturePointer(el: Element, pointerId: number) {
  try {
    (el as HTMLElement).setPointerCapture?.(pointerId);
  } catch {
    /* pointer capture is best-effort */
  }
}

function releasePointer(el: Element, pointerId: number) {
  try {
    (el as HTMLElement).releasePointerCapture?.(pointerId);
  } catch {
    /* pointer capture is best-effort */
  }
}

interface WindowFrameProps {
  win: CanvasWindow;
  /** Opened after the canvas mounted: plays the opening transition (a hot swap does not replay it) */
  fresh: boolean;
  onClose: (id: string) => void;
  focused: boolean;
  zoom: number;
  chrome: CanvasWindowChrome;
  renderBody: (win: CanvasWindow, focused: boolean) => React.ReactNode;
  onState: (update: (prev: CanvasState) => CanvasState) => void;
}

function CanvasWindowFrame({ win, fresh, onClose, focused, zoom, chrome, renderBody, onState }: WindowFrameProps) {
  const drag = useRef<{
    pointerId: number;
    startX: number;
    startY: number;
    x: number;
    y: number;
    zoom: number;
  } | null>(null);
  const resize = useRef<{
    pointerId: number;
    startX: number;
    startY: number;
    w: number;
    h: number;
    zoom: number;
  } | null>(null);

  const raise = () => {
    if (!focused) onState((prev) => focusWindow(prev, win.id));
  };

  const onStripPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    const target = e.target as Element;
    if (target.closest('button, input, textarea, select, a, [data-no-window-drag]')) return;
    e.preventDefault();
    e.stopPropagation();
    // The frame takes focus, so Esc and Cmd+W act on this window
    (e.currentTarget.closest('.rex-window') as HTMLElement | null)?.focus({ preventScroll: true });
    drag.current = {
      pointerId: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      x: win.x,
      y: win.y,
      zoom,
    };
    capturePointer(e.currentTarget, e.pointerId);
  };

  const onStripPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d || d.pointerId !== e.pointerId) return;
    const dx = (e.clientX - d.startX) / d.zoom;
    const dy = (e.clientY - d.startY) / d.zoom;
    onState((prev) => moveWindow(prev, win.id, d.x + dx, d.y + dy));
  };

  const endDrag = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!drag.current || drag.current.pointerId !== e.pointerId) return;
    drag.current = null;
    releasePointer(e.currentTarget, e.pointerId);
  };

  const onResizePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    resize.current = {
      pointerId: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      w: win.w,
      h: win.h,
      zoom,
    };
    capturePointer(e.currentTarget, e.pointerId);
  };

  const onResizePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const r = resize.current;
    if (!r || r.pointerId !== e.pointerId) return;
    const dw = (e.clientX - r.startX) / r.zoom;
    const dh = (e.clientY - r.startY) / r.zoom;
    onState((prev) =>
      resizeWindow(
        prev,
        win.id,
        Math.min(MAX_WINDOW_W, Math.max(MIN_WINDOW_W, r.w + dw)),
        Math.min(MAX_WINDOW_H, Math.max(MIN_WINDOW_H, r.h + dh)),
      ),
    );
  };

  const endResize = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!resize.current || resize.current.pointerId !== e.pointerId) return;
    resize.current = null;
    releasePointer(e.currentTarget, e.pointerId);
  };

  return (
    <div
      className={`rex-window${focused ? ' focused' : ''}${win.content.kind === 'session' ? ' rex-window-session' : ' rex-window-view'}${fresh ? ' rex-window-new' : ''}${win.closing ? ' closing' : ''}`}
      tabIndex={-1}
      role="group"
      aria-label={chrome.title}
      data-window-id={win.id}
      data-window-kind={win.content.kind}
      style={{ left: win.x, top: win.y, width: win.w, height: win.h, zIndex: win.z }}
      onPointerDownCapture={raise}
    >
      <div
        className="rex-window-strip"
        onPointerDown={onStripPointerDown}
        onPointerMove={onStripPointerMove}
        onPointerUp={endDrag}
        onPointerCancel={endDrag}
      >
        <span className="rex-window-title">{chrome.heading}</span>
        <span className="rex-window-actions">
          {chrome.actions}
          <button
            type="button"
            className="rex-window-btn"
            aria-label={`Close ${chrome.title}`}
            title="Close window"
            onClick={(e) => {
              e.stopPropagation();
              onClose(win.id);
            }}
          >
            <X size={12} />
          </button>
        </span>
      </div>
      <div className="rex-window-body">
        <WindowBoundary>{renderBody(win, focused)}</WindowBoundary>
      </div>
      <div
        className="rex-window-resize"
        title="Resize window"
        aria-hidden="true"
        onPointerDown={onResizePointerDown}
        onPointerMove={onResizePointerMove}
        onPointerUp={endResize}
        onPointerCancel={endResize}
      />
    </div>
  );
}

export default function RexCanvas({
  state,
  onState,
  chrome,
  renderBody,
  empty,
  fitRequest = 0,
  extras,
  extrasBounds,
  onSize,
  base,
  onClose,
}: RexCanvasProps) {
  // Windows already there at mount (a hot swap) do not play the opening transition again
  const initialIds = useRef(new Set(state.windows.map((w) => w.id)));
  const close = useCallback(
    (id: string) => (onClose ? onClose(id) : onState((prev) => closeWindow(prev, id))),
    [onClose, onState],
  );
  // A window left mid-close by a hot swap has lost its timer: finish it now
  useEffect(() => {
    onState((prev) => prev.windows.filter((w) => w.closing).reduce((next, w) => closeWindow(next, w.id), prev));
  }, [onState]);
  const surfaceRef = useRef<HTMLDivElement>(null);
  const [panning, setPanning] = useState(false);
  const pan = useRef<{
    pointerId: number;
    startX: number;
    startY: number;
    vx: number;
    vy: number;
  } | null>(null);

  const measure = useCallback((): CanvasSize => {
    const el = surfaceRef.current;
    const winW = typeof window !== 'undefined' ? window.innerWidth : 0;
    const winH = typeof window !== 'undefined' ? window.innerHeight : 0;
    const w = el?.clientWidth || winW || 1200;
    const h = el?.clientHeight || winH || 800;
    return { w, h };
  }, []);

  useLayoutEffect(() => {
    const report = () => onSize?.(measure());
    report();
    const el = surfaceRef.current;
    let observer: ResizeObserver | undefined;
    if (el && typeof ResizeObserver !== 'undefined') {
      observer = new ResizeObserver(report);
      observer.observe(el);
    }
    window.addEventListener('resize', report);
    return () => {
      observer?.disconnect();
      window.removeEventListener('resize', report);
    };
  }, [measure, onSize]);

  const fitAll = useCallback(() => {
    const surface = measure();
    onState((prev) =>
      setViewport(prev, fitViewport([...prev.windows, ...(extrasBounds?.(prev.windows) ?? [])], surface)),
    );
  }, [measure, onState, extrasBounds]);

  const lastFit = useRef(fitRequest);
  useEffect(() => {
    if (fitRequest === lastFit.current) return;
    lastFit.current = fitRequest;
    fitAll();
  }, [fitRequest, fitAll]);

  useEffect(() => {
    const el = surfaceRef.current;
    if (!el) return;
    const onWheel = (event: WheelEvent) => {
      const target = event.target as Element | null;
      if (target?.closest?.('.rex-window, .rex-agent-card, .rex-canvas-empty, .rex-canvas-hud, .rex-canvas-base')) return;
      event.preventDefault();
      const unit =
        event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? el.clientHeight || 800 : 1;
      const dx = event.deltaX * unit;
      const dy = event.deltaY * unit;
      if (event.ctrlKey || event.metaKey) {
        const rect = el.getBoundingClientRect();
        const factor = Math.exp(-dy * 0.00175);
        const sx = event.clientX - rect.left;
        const sy = event.clientY - rect.top;
        onState((prev) => setViewport(prev, zoomViewportAt(prev.viewport, factor, sx, sy)));
      } else {
        onState((prev) =>
          setViewport(prev, {
            x: prev.viewport.x - dx,
            y: prev.viewport.y - dy,
            zoom: prev.viewport.zoom,
          }),
        );
      }
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  }, [onState]);

  const onSurfacePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 && e.button !== 1) return;
    const target = e.target as Element;
    if (target.closest('.rex-window, .rex-canvas-empty, .rex-canvas-hud, .rex-canvas-base')) return;
    e.preventDefault();
    pan.current = {
      pointerId: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      vx: state.viewport.x,
      vy: state.viewport.y,
    };
    capturePointer(e.currentTarget, e.pointerId);
    setPanning(true);
  };

  const onSurfacePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const p = pan.current;
    if (!p || p.pointerId !== e.pointerId) return;
    const dx = e.clientX - p.startX;
    const dy = e.clientY - p.startY;
    onState((prev) =>
      setViewport(prev, { x: p.vx + dx, y: p.vy + dy, zoom: prev.viewport.zoom }),
    );
  };

  const endSurfacePan = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!pan.current || pan.current.pointerId !== e.pointerId) return;
    pan.current = null;
    setPanning(false);
    releasePointer(e.currentTarget, e.pointerId);
  };

  const zoomAtCenter = (factor: number) => {
    const surface = measure();
    onState((prev) =>
      setViewport(prev, zoomViewportAt(prev.viewport, factor, surface.w / 2, surface.h / 2)),
    );
  };

  const resetZoom = () => {
    const surface = measure();
    onState((prev) => {
      const factor = 1 / prev.viewport.zoom;
      return setViewport(prev, zoomViewportAt(prev.viewport, factor, surface.w / 2, surface.h / 2));
    });
  };

  const { x, y, zoom } = state.viewport;

  return (
    <div
      ref={surfaceRef}
      className={`rex-canvas${panning ? ' panning' : ''}`}
      data-panning={panning ? '' : undefined}
      onPointerDown={onSurfacePointerDown}
      onPointerMove={onSurfacePointerMove}
      onPointerUp={endSurfacePan}
      onPointerCancel={endSurfacePan}
    >
      {base ? (
        <div className="rex-canvas-base">{base}</div>
      ) : (
        <div
          className="rex-canvas-grid"
          aria-hidden="true"
          style={{
            backgroundSize: `${28 * zoom}px ${28 * zoom}px`,
            backgroundPosition: `${x}px ${y}px`,
          }}
        />
      )}
      <div
        className="rex-canvas-world"
        style={{ transform: `translate(${x}px, ${y}px) scale(${zoom})` }}
      >
        {state.windows.map((win) => {
          const winChrome = chrome(win);
          return (
            <CanvasWindowFrame
              key={win.id}
              win={win}
              fresh={!initialIds.current.has(win.id)}
              onClose={close}
              focused={state.focusedId === win.id}
              zoom={zoom}
              chrome={winChrome}
              renderBody={renderBody}
              onState={onState}
            />
          );
        })}
        {extras}
      </div>
      {state.windows.length === 0 && empty ? <div className="rex-canvas-empty">{empty}</div> : null}
      <div
        className="rex-canvas-hud"
        aria-label="Canvas zoom"
        onPointerDown={(e) => e.stopPropagation()}
      >
        <button
          type="button"
          className="rex-hud-btn"
          aria-label="Zoom out"
          title="Zoom out"
          onClick={() => zoomAtCenter(1 / 1.2)}
        >
          <Minus size={13} />
        </button>
        <button
          type="button"
          className="rex-hud-btn rex-hud-zoom"
          aria-label="Reset zoom"
          title="Reset zoom to 100%"
          onClick={resetZoom}
        >
          {Math.round(zoom * 100)}%
        </button>
        <button
          type="button"
          className="rex-hud-btn"
          aria-label="Zoom in"
          title="Zoom in"
          onClick={() => zoomAtCenter(1.2)}
        >
          <Plus size={13} />
        </button>
        <button
          type="button"
          className="rex-hud-btn"
          aria-label="Fit windows"
          title="Fit windows on canvas"
          onClick={fitAll}
        >
          <Maximize2 size={13} />
        </button>
      </div>
    </div>
  );
}

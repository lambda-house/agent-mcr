import { create } from 'zustand';
import { persist } from 'zustand/middleware';

interface RexModeState {
  enabled: boolean;
  setEnabled: (enabled: boolean) => void;
  toggle: () => void;
}

export const useRexMode = create<RexModeState>()(
  persist(
    (set) => ({
      enabled: false,
      setEnabled: (enabled) => set({ enabled }),
      toggle: () => set((s) => ({ enabled: !s.enabled })),
    }),
    {
      name: 'agent-mcr-rex-mode',
      version: 1,
      partialize: (s) => ({ enabled: s.enabled }),
    },
  ),
);

/** Agent MCR's logo, as src-tauri/icons/icon.svg has it: a cell for each agent, and the blue one calls you. */
export function CellsLogo({ size = 40 }: { size?: number }) {
  return <svg className="mcr-logo" width={size} height={size} viewBox="0 0 64 64" aria-hidden="true">
    <path fill="currentColor" d="M4 8Q4 4 8 4L19.94 4Q23.94 4 23.25 7.94L20.3 24.77Q19.61 28.71 15.62 28.58L8 28.33Q4 28.2 4 24.2ZM16.59 56.2Q15.33 60 11.33 60L8 60Q4 60 4 56L4 36.21Q4 32.21 8 32.34L16.29 32.61Q20.29 32.74 21.73 34.56L21.73 34.56Q23.18 36.39 21.92 40.18ZM38.89 56Q39.07 60 35.07 60L23.54 60Q19.54 60 20.8 56.2L25.38 42.43Q26.64 38.64 30.36 40.12L34.59 41.8Q38.3 43.27 38.49 47.27ZM56.2 38.74Q60 37.48 60 41.48L60 56Q60 60 56 60L47.07 60Q43.07 60 42.89 56L42.49 47.31Q42.31 43.32 46.11 42.07Z"/>
    <path fill="var(--accent)" d="M27.31 7.94Q28 4 32 4L56 4Q60 4 60 8L60 29.27Q60 33.27 56.2 34.53L44.11 38.51Q40.31 39.77 36.59 38.29L30.37 35.81Q26.65 34.33 25.03 32.28L25.03 32.28Q23.41 30.23 24.1 26.29Z"/>
  </svg>;
}

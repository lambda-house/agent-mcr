// The Units screen on the fixture, without the app:
//   npx vite --port 1476 --host 127.0.0.1
//   http://127.0.0.1:1476/src/components/units/standalone.html   (?gaps: roles missing, ?light)
// There is no parser here: of the edits only the fixture's four give their real error, such as
// `max_rounds: 4 ` to `max_rounds: 99 `. Import takes the exported text; Export downloads it.
import { createRoot } from 'react-dom/client';
import '@lambda-house/tokens/tokens.css';
import '@lambda-house/ui/ui.css';
import Units from './Units';
import { exported, fixtureCodec, gaps, shipped } from './fixture';

const query = new URLSearchParams(location.search);
if (query.has('light')) document.documentElement.dataset.theme = 'light';

createRoot(document.getElementById('root')!).render(<Units
  shipped={shipped}
  codec={fixtureCodec(query.has('gaps') ? gaps : [])}
  onImport={async () => exported}
  onExport={async (fileName, yaml) => {
    const link = document.createElement('a');
    link.href = URL.createObjectURL(new Blob([yaml], { type: 'application/yaml' }));
    link.download = fileName;
    link.click();
    URL.revokeObjectURL(link.href);
    return true;
  }}
/>);

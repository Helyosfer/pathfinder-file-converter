import { createRoot } from 'react-dom/client';
import '@fontsource/ibm-plex-sans/400.css';
import '@fontsource/ibm-plex-sans/500.css';
import '@fontsource/ibm-plex-sans/600.css';
import { initI18n } from './i18n';
import App from './App';
import './index.css';

// Derlenmiş uygulamada web görünümünün kendi sağ tık menüsü (Yeniden yükle) kapalı:
// yenileme süren dönüşümleri arayüzden koparırdı.
if (import.meta.env.PROD) {
  document.addEventListener('contextmenu', (e) => e.preventDefault());
}

void initI18n().then(() => {
  createRoot(document.getElementById('root')!).render(<App />);
});

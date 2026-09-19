import { createRoot } from 'react-dom/client';
import App from './App.jsx';

const CONTAINER_ID = 'gaugedata-sovereign-root';
let container = document.getElementById(CONTAINER_ID);

if (!container) {
    container = document.createElement('div');
    container.id = CONTAINER_ID;
    document.body.appendChild(container);
}

createRoot(container).render(<App />);
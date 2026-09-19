import React, { useState, useEffect } from 'react';
import FluxDashboard from './components/FluxDashboard';
// import TelemetryLens from './components/TelemetryLens'; // Restore if you still want the green box

export default function App() {
  const [fluxOpen, setFluxOpen] = useState(false);

  // Global Interrupt: Ctrl + Shift + F toggles the Master Interface
  useEffect(() => {
    const handleKey = (e) => {
      if (e.ctrlKey && e.shiftKey && e.key === 'F') {
        setFluxOpen(prev => !prev);
      }
    };
    window.addEventListener('keydown', handleKey);
    return () => window.removeEventListener('keydown', handleKey);
  }, []);

  return (
    <>
      {/* No wrapper divs. Zero CSS cascade pollution. */}
      <FluxDashboard isOpen={fluxOpen} onClose={() => setFluxOpen(false)} />
    </>
  );
}
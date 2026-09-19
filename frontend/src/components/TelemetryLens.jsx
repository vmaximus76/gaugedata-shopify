import React from 'react';

export default function TelemetryLens() {
    return (
        <div style={{
            position: 'fixed',
            bottom: '20px',
            left: '20px',
            zIndex: '2147483646',
            background: 'rgba(0, 0, 0, 0.8)',
            border: '2px solid #00ff00',
            color: '#00ff00',
            padding: '10px',
            fontFamily: 'monospace',
            pointerEvents: 'none' // Telemetry is read-only, do not block clicks
        }}>
            TELEMETRY_STREAM_ACTIVE
        </div>
    );
}
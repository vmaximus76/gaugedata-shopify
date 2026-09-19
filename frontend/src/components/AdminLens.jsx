import React from 'react';
import { createPortal } from 'react-dom';

export default function AdminLens({ isOpen, onClose }) {
    if (!isOpen) return null;

    return createPortal(
        <div style={{
            position: 'fixed',
            bottom: '20px',
            right: '20px',
            zIndex: '2147483647',
            width: '300px',
            background: '#000',
            border: '3px solid #ff00ff',
            color: '#ff00ff',
            padding: '15px',
            fontFamily: 'monospace',
            pointerEvents: 'auto'
        }}>
            <div style={{ display: 'flex', justifyContent: 'space-between' }}>
                <span>DEBUG_CORE</span>
                <button onClick={onClose} style={{ cursor: 'pointer' }}>X</button>
            </div>
            <p style={{ fontSize: '12px' }}>STATUS: SOVEREIGN_DAEMON_ONLINE</p>
            <button 
                onClick={() => console.log("Memory Flushed")} 
                style={{ width: '100%', cursor: 'pointer', marginTop: '10px' }}
            >
                FLUSH_MEMORY
            </button>
        </div>,
        document.body
    );
}
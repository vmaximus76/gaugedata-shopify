import React, { useState, useEffect } from 'react';
import { useBinaryObserver } from '../hooks/useBinaryObserver';

export default function TradeMarket() {
    const data = useBinaryObserver('http://localhost:8080');
    const [action, setAction] = useState(null);

    useEffect(() => {
        if (!data) return;

        const decoder = new TextDecoder('utf-8');
        const payloadString = decoder.decode(data.payload).replace(/\0/g, '');

        // ACTION LOGIC: Strict No-Pattern-Match Rule
        // Triggers must be exact to prevent hallucination
        if (payloadString === "CART_ADD:SKU_90210") {
            setAction({
                type: "UPSELL_DEPLOYED",
                message: "High-Value Item Detected. Pushing Secondary Offer.",
                actionText: "ADD WARRANTY - $19.99"
            });
        } else if (payloadString === "CART_CLEAR" || payloadString.startsWith("SYSTEM")) {
            // Clean Exit Guarantee
            setAction(null); 
        }
    }, [data?.event_id]); // Re-evaluate ONLY when a new event_id is generated

    if (!action) return null;

    return (
        <div style={styles.container}>
            <div style={styles.header}>⚡ TRADEMARKET PROTOCOL ACTIVE</div>
            <div style={styles.body}>{action.message}</div>
            <button style={styles.btn}>{action.actionText}</button>
        </div>
    );
}

const styles = {
    container: {
        position: 'absolute',
        top: '20px',
        right: '20px',
        width: '300px',
        backgroundColor: '#111',
        border: '2px solid #ff0055',
        color: '#fff',
        padding: '20px',
        fontFamily: 'monospace',
        boxShadow: '0 0 20px rgba(255, 0, 85, 0.3)',
        zIndex: 100,
    },
    header: { color: '#ff0055', fontWeight: 'bold', marginBottom: '15px' },
    body: { marginBottom: '20px', fontSize: '14px', lineHeight: '1.4' },
    btn: {
        width: '100%', padding: '10px', backgroundColor: '#ff0055', 
        color: '#fff', border: 'none', cursor: 'pointer', 
        fontWeight: 'bold', textTransform: 'uppercase'
    }
};
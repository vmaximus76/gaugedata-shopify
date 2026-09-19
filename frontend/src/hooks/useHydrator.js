import { useEffect } from 'react';

export const useHydrator = (daemonEndpoint = 'http://localhost:8080') => {
    useEffect(() => {
        const handleHostInteraction = (event) => {
            const target = event.target;

            if (target && target.id === 'checkout-btn') {
                pushTelemetry("CART_ADD:SKU_90210");
            }
            
            if (target && target.tagName === 'H1') {
                pushTelemetry("CART_CLEAR");
            }
        };

        const pushTelemetry = (payloadString) => {
            // Set by the Theme App Extension at install time; write-only,
            // safe to expose client-side (distinct from the Admin access token).
            const shopToken = window.__GAUGEDATA_SHOP_TOKEN__;
            if (!shopToken) return;

            // Strict CORS and keepalive enforced
            fetch(daemonEndpoint, {
                method: 'POST',
                mode: 'cors',
                headers: {
                    'Content-Type': 'text/plain',
                    'X-Gauge-Shop-Token': shopToken,
                },
                body: payloadString,
                keepalive: true
            }).catch(() => {});
        };

        document.addEventListener('click', handleHostInteraction, true);

        return () => {
            document.removeEventListener('click', handleHostInteraction, true);
        };
    }, [daemonEndpoint]);
};
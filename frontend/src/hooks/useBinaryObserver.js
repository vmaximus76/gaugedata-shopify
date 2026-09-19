import { useEffect, useRef, useState } from 'react';

// The Inspector: Standard IEEE 802.3 CRC32 Implementation
const computeCRC32 = (bytes) => {
    let crc = 0xFFFFFFFF;
    for (let i = 0; i < bytes.length; i++) {
        crc ^= bytes[i];
        for (let j = 0; j < 8; j++) {
            crc = (crc >>> 1) ^ ((crc & 1) ? 0xEDB88320 : 0);
        }
    }
    return (crc ^ 0xFFFFFFFF) >>> 0;
};

export const useBinaryObserver = (endpoint = 'http://localhost:8080') => {
    const [telemetry, setTelemetry] = useState(null);
    const loopRef = useRef(null);
    const isFetching = useRef(false);

    useEffect(() => {
        const abortController = new AbortController();
        let isActive = true;

        const observe = async () => {
            if (!isActive) return;

            // Set by the Theme App Extension at install time; write-only,
            // safe to expose client-side (distinct from the Admin access token).
            // Travels as a query param rather than a header so this plain
            // cross-origin GET doesn't force a CORS preflight on every poll.
            const shopToken = window.__GAUGEDATA_SHOP_TOKEN__;

            if (!isFetching.current && shopToken) {
                isFetching.current = true;
                try {
                    const url = `${endpoint}?token=${encodeURIComponent(shopToken)}`;
                    const response = await fetch(url, {
                        cache: 'no-store',
                        signal: abortController.signal
                    });

                    const buffer = await response.arrayBuffer();

                    if (buffer.byteLength >= 64) {
                        const view = new DataView(buffer);
                        
                        // 1. Extract raw data and checksum
                        const rawPayload = new Uint8Array(buffer, 20, 40);
                        const providedChecksum = view.getUint32(60, true);
                        
                        // 2. Independently verify the math
                        const calculatedChecksum = computeCRC32(rawPayload);

                        // 3. The Honesty Constraint: Drop frame if corrupted
                        if (calculatedChecksum === providedChecksum) {
                            const data = {
                                magic: view.getUint32(0, true),
                                event_id: view.getBigUint64(4, true).toString(),
                                timestamp: view.getBigUint64(12, true).toString(),
                                payload: rawPayload,
                                checksum: providedChecksum
                            };
                            setTelemetry(data);
                        }
                    }
                } catch (err) {
                    // Suppress abort errors, drop frame silently
                } finally {
                    isFetching.current = false;
                }
            }
            
            loopRef.current = requestAnimationFrame(observe);
        };

        loopRef.current = requestAnimationFrame(observe);

        return () => {
            isActive = false;
            abortController.abort();
            if (loopRef.current) cancelAnimationFrame(loopRef.current);
        };
    }, [endpoint]);

    return telemetry;
};
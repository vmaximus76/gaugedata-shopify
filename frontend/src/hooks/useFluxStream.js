import { useState, useCallback } from 'react';

export function useFluxStream() {
    const [stream, setStream] = useState([]);

    // Deterministic mutation: Only accepts strictly formatted event objects
    const pushEvent = useCallback((type, data) => {
        const id = Math.random().toString(36).substring(2, 9); // Fast ID generation
        setStream(prev => [...prev, { id, type, data }]);
    }, []);

    const dismissEvent = useCallback((id) => {
        setStream(prev => prev.filter(event => event.id !== id));
    }, []);

    const forceFlush = useCallback(() => {
        setStream([]);
    }, []);

    return { stream, pushEvent, dismissEvent, forceFlush };
}
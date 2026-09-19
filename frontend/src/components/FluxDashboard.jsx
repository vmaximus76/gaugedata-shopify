import React, { useState, useRef, useEffect } from 'react';
import { createPortal } from 'react-dom';
import { Zap, Shield, Send, SkipForward } from 'lucide-react';
import { AdminWrapper, WeatherCard, TaskCard, BriefingCard } from './StreamCards';
import { useFluxStream } from '../hooks/useFluxStream';

export default function FluxDashboard({ isOpen, onClose }) {
    const { stream, pushEvent, dismissEvent, forceFlush } = useFluxStream();
    const [command, setCommand] = useState('');
    const endRef = useRef(null);

    // Auto-scroll to newest event
    useEffect(() => { endRef.current?.scrollIntoView({ behavior: 'smooth' }); }, [stream]);

    if (!isOpen) return null;

    const executeCommand = async (e) => {
        if (e.key === 'Enter' || e.type === 'click') {
            if (!command.trim()) return;
            
            // DEMO ROUTING: In production, this fires a fetch POST to Rust daemon
            if (command.toUpperCase() === 'TEST TASK') {
                pushEvent('task', { title: "Command Executed", description: "Manual task injected via CLI.", brand: { name: "SysAdmin", color: "#000" } });
            } else {
                pushEvent('briefing', { headline: "Command Logged", points: [`User input: ${command}`], brand: { name: "SysAdmin", color: "#000" } });
            }
            setCommand('');
        }
    };

    return createPortal(
        <div style={{
            position: 'fixed', top: '20px', right: '20px', bottom: '20px', width: '450px',
            backgroundColor: '#f8fafc', borderRadius: '32px', border: '1px solid #e2e8f0',
            boxShadow: '-10px 10px 50px rgba(0,0,0,0.15)', zIndex: 2147483647,
            display: 'flex', flexDirection: 'column', overflow: 'hidden'
        }}>
            
            {/* Header */}
            <header className="h-20 border-b border-slate-200 px-6 flex items-center justify-between bg-white shrink-0">
                <div className="flex items-center gap-3">
                    <div className="w-10 h-10 rounded-xl bg-indigo-600 flex items-center justify-center text-white"><Shield size={20} /></div>
                    <div>
                        <h2 className="text-xs font-black text-slate-900 uppercase tracking-widest">Flux_Engine</h2>
                        <div className="text-[10px] font-bold text-emerald-500 uppercase tracking-widest">Sovereign Link Active</div>
                    </div>
                </div>
                <button onClick={onClose} className="text-slate-400 hover:text-slate-900 font-black text-xl">×</button>
            </header>

            {/* Stream Feed */}
            <div className="flex-1 overflow-y-auto px-6 pt-6 pb-32 no-scrollbar">
                <div className="space-y-6">
                    {stream.length === 0 && (
                        <div className="py-20 border-2 border-dashed border-slate-200 rounded-[2rem] text-center flex flex-col items-center">
                            <Zap className="mb-4 text-slate-300" size={32} />
                            <p className="text-[10px] font-black uppercase tracking-widest text-slate-400">Awaiting Telemetry...</p>
                        </div>
                    )}
                    {stream.map((event) => (
                        <AdminWrapper key={event.id} onDismiss={() => dismissEvent(event.id)}>
                            {event.type === 'weather' && <WeatherCard data={event.data} />}
                            {event.type === 'task' && <TaskCard data={event.data} />}
                            {event.type === 'briefing' && <BriefingCard data={event.data} />}
                        </AdminWrapper>
                    ))}
                    <div ref={endRef} className="h-4" />
                </div>
            </div>

            {/* Command Interface */}
            <div className="absolute bottom-0 left-0 right-0 p-6 bg-gradient-to-t from-[#f8fafc] via-[#f8fafc]/90 to-transparent">
                <div className="bg-white border border-slate-200 rounded-2xl p-2 flex items-center gap-2 shadow-xl">
                    <div className="w-10 h-10 rounded-xl bg-indigo-50 flex items-center justify-center text-indigo-500 shrink-0"><Zap size={18} /></div>
                    <input 
                        value={command} onChange={(e) => setCommand(e.target.value)} onKeyDown={executeCommand}
                        type="text" placeholder="Issue Daemon Command..."
                        className="flex-1 bg-transparent border-none outline-none px-2 text-sm font-medium text-slate-900"
                    />
                    <button onClick={executeCommand} className="w-10 h-10 rounded-xl bg-slate-900 text-white flex items-center justify-center hover:bg-slate-800 transition-all shadow-md">
                        <Send size={16} />
                    </button>
                </div>
                <div className="flex justify-center mt-3">
                    <button onClick={forceFlush} className="text-[9px] font-black text-slate-400 hover:text-rose-500 uppercase tracking-[0.2em] flex items-center gap-1 transition-colors">
                        <SkipForward size={10} /> Force Flush Memory
                    </button>
                </div>
            </div>
        </div>,
        document.body
    );
}
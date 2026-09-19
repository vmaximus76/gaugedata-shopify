import React from 'react';
import { Sun, CheckCircle, Zap, Music, Play, Trash2 } from 'lucide-react';

const CardHeader = ({ brand, isDark = false }) => (
  <div className={`flex items-center justify-between mb-4 pb-3 border-b ${isDark ? 'border-white/10' : 'border-slate-100'}`}>
    <div className="flex items-center gap-2">
      <div className="w-6 h-6 rounded-lg flex items-center justify-center text-[10px] font-bold text-white" style={{ backgroundColor: brand.color }}>
        {brand.name.substring(0, 1)}
      </div>
      <span className={`text-[11px] font-black uppercase tracking-wider ${isDark ? 'text-white' : 'text-slate-800'}`}>
        {brand.name}
      </span>
    </div>
  </div>
);

export const AdminWrapper = ({ children, onDismiss }) => (
  <div className="relative group flex items-start gap-4 animate-in fade-in slide-in-from-bottom-4 duration-500">
    <div className="flex-1 min-w-0">{children}</div>
    <div className="flex flex-col opacity-0 group-hover:opacity-100 transition-opacity pt-4 shrink-0">
      <button onClick={onDismiss} className="p-2 bg-white rounded-xl shadow-sm border border-slate-100 text-slate-400 hover:text-rose-600 transition-colors">
        <Trash2 size={16} />
      </button>
    </div>
  </div>
);

export const WeatherCard = ({ data }) => (
  <div className="bg-gradient-to-br from-indigo-500 to-purple-600 rounded-[2rem] p-6 text-white shadow-xl relative overflow-hidden">
    <CardHeader brand={data.brand} isDark={true} />
    <div className="flex justify-between items-center">
      <div>
        <span className="text-[10px] font-black tracking-[0.2em] uppercase opacity-70 block mb-1">Climate</span>
        <h3 className="text-4xl font-black leading-none">{data.temp}°</h3>
        <p className="text-indigo-100 font-bold uppercase text-xs tracking-widest mt-1">{data.condition}</p>
      </div>
      <Sun size={48} className="text-yellow-300 animate-pulse" />
    </div>
  </div>
);

export const TaskCard = ({ data }) => (
  <div className="bg-white rounded-[2rem] p-6 shadow-sm border border-slate-100">
    <CardHeader brand={data.brand} />
    <div className="flex items-center gap-2 mb-3">
      <CheckCircle size={16} className="text-emerald-500" />
      <span className="text-[10px] font-black text-slate-400 uppercase tracking-[0.2em]">Action Required</span>
    </div>
    <h3 className="text-xl font-black text-slate-900 uppercase leading-tight mb-2">{data.title}</h3>
    <p className="text-slate-500 text-sm font-medium mb-4">{data.description}</p>
    <button className="w-full bg-slate-900 text-white py-3 rounded-xl text-[10px] font-black uppercase tracking-widest hover:bg-slate-800 transition-colors">
      Execute Protocol
    </button>
  </div>
);

export const BriefingCard = ({ data }) => (
  <div className="bg-[#fffdf5] rounded-[2rem] p-6 border border-amber-100/50 shadow-sm">
    <CardHeader brand={data.brand} />
    <div className="flex items-center gap-2 mb-3">
      <Zap size={16} className="text-amber-500 fill-amber-500" />
      <span className="text-[10px] font-black text-amber-600/70 uppercase tracking-[0.2em]">Intelligence</span>
    </div>
    <h3 className="text-lg font-serif italic text-slate-900 leading-tight mb-4">{data.headline}</h3>
    <div className="space-y-3">
      {data.points.map((point, idx) => (
        <div key={idx} className="flex gap-3 items-start">
          <span className="text-[10px] font-black w-5 h-5 rounded-full bg-amber-500/10 text-amber-600 flex items-center justify-center shrink-0">{idx + 1}</span>
          <p className="text-xs text-slate-600 font-medium leading-relaxed">{point}</p>
        </div>
      ))}
    </div>
  </div>
);
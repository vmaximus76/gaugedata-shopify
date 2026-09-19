import React, { useState, useEffect, useRef } from 'react';
import { 
  Terminal, Activity, Zap, ShieldAlert, TrendingUp, ChevronRight,
  Send, CheckCircle2, Layers, LayoutDashboard, Megaphone, ArrowRight,
  Maximize2, Minimize2, Tag, Target, Settings2, Mail, MessageSquare,
  MonitorSmartphone, BellRing, Users, ChevronLeft, GitBranch, SplitSquareHorizontal,
  FormInput, BarChart3
} from 'lucide-react';

// --- Theme Configurator for Channels ---
const getThemeConfig = (channel) => {
  const themes = {
    email: {
      bg: 'bg-indigo-50/50', border: 'border-indigo-100',
      iconBg: 'bg-indigo-100', iconText: 'text-indigo-600',
      btnBg: 'bg-indigo-600', btnHover: 'hover:bg-indigo-700',
      focusRing: 'focus:ring-indigo-500/20 focus:border-indigo-500'
    },
    sms: {
      bg: 'bg-emerald-50/50', border: 'border-emerald-100',
      iconBg: 'bg-emerald-100', iconText: 'text-emerald-600',
      btnBg: 'bg-emerald-600', btnHover: 'hover:bg-emerald-700',
      focusRing: 'focus:ring-emerald-500/20 focus:border-emerald-500'
    },
    in_app: {
      bg: 'bg-sky-50/50', border: 'border-sky-100',
      iconBg: 'bg-sky-100', iconText: 'text-sky-600',
      btnBg: 'bg-sky-600', btnHover: 'hover:bg-sky-700',
      focusRing: 'focus:ring-sky-500/20 focus:border-sky-500'
    },
    push: {
      bg: 'bg-rose-50/50', border: 'border-rose-100',
      iconBg: 'bg-rose-100', iconText: 'text-rose-600',
      btnBg: 'bg-rose-600', btnHover: 'hover:bg-rose-700',
      focusRing: 'focus:ring-rose-500/20 focus:border-rose-500'
    }
  };
  return themes[channel] || themes.email;
};

const getBadgeStyles = (color, isDark = false) => {
  const map = {
    cyan: isDark ? 'bg-cyan-500/10 text-cyan-400 border-cyan-500/30' : 'bg-cyan-50 text-cyan-600 border-cyan-200',
    emerald: isDark ? 'bg-emerald-500/10 text-emerald-400 border-emerald-500/30' : 'bg-emerald-50 text-emerald-600 border-emerald-200',
    amber: isDark ? 'bg-amber-500/10 text-amber-400 border-amber-500/30' : 'bg-amber-50 text-amber-600 border-amber-200',
    indigo: isDark ? 'bg-indigo-500/10 text-indigo-400 border-indigo-500/30' : 'bg-indigo-50 text-indigo-600 border-indigo-200',
    pink: isDark ? 'bg-pink-500/10 text-pink-400 border-pink-500/30' : 'bg-pink-50 text-pink-600 border-pink-200',
    slate: isDark ? 'bg-slate-500/10 text-slate-400 border-slate-500/30' : 'bg-slate-100 text-slate-600 border-slate-200',
  };
  return map[color] || map.slate;
};

const translateEvent = (hex, event) => {
  const dictionary = {
    '0x01': { label: 'Page View' }, '0x04': { label: 'Item Added to Cart' },
    '0x02': { label: 'Traffic Spike' }, '0x08': { label: 'Checkout Started' },
    '0x0A': { label: 'System Check' }, '0xFF': { label: 'Manual Command' },
    '0xDD': { label: 'Marketing Action' }, '0xFA': { label: 'Campaign Saved' },
    '0x00': { label: 'System Task' }
  };
  return dictionary[hex] || { label: event };
};

const getCurrentTime = () => new Date().toLocaleTimeString('en-US', { hour12: false, hour: '2-digit', minute:'2-digit', second:'2-digit' });

export default function App() {
  const [viewMode, setViewMode] = useState('marketing'); // Defaulting to marketing to see the shell
  const [marketingTab, setMarketingTab] = useState('dashboard');
  
  // Shell State
  const [isLeftOpen, setIsLeftOpen] = useState(true);
  const [isRightOpen, setIsRightOpen] = useState(true);
  const [isLensExpanded, setIsLensExpanded] = useState(false);
  
  const isDark = viewMode === 'telemetry';

  const [logs, setLogs] = useState([
    { id: 1, time: getCurrentTime(), hex: '0x00', event: 'SYS_INIT', details: 'Appliance boot sequence complete.', color: 'slate' },
    { id: 2, time: getCurrentTime(), hex: '0x0A', event: 'BRIDGE_UP', details: 'Zero-allocation memory pipe connected.', color: 'cyan' },
    { id: 3, time: getCurrentTime(), hex: '0x0B', event: 'LISTENING', details: 'Awaiting raw telemetry from daemon...', color: 'slate' }
  ]);
  
  const [command, setCommand] = useState("");
  const [deployedActions, setDeployedActions] = useState({});

  const [customPlays, setCustomPlays] = useState([
    {
      id: 'custom_20', title: 'Evergreen 20% Winback',
      description: 'Automatically shows a 20% discount to returning visitors.',
      actionText: 'Activate 20% Offer', commandHex: '0x8A_DISC_20',
      theme: getThemeConfig('email')
    },
    {
      id: 'custom_10', title: '10% New Customer Promo',
      description: 'A quick 10% offer targeted at new website visitors.',
      actionText: 'Activate 10% Offer', commandHex: '0x8A_DISC_10',
      theme: getThemeConfig('sms')
    }
  ]);

  const [draftPlay, setDraftPlay] = useState({ title: '', discount: '', description: '', channel: 'email' });

  useEffect(() => {
    const mockEvents = [
      { hex: '0x01', event: 'PAGE_VIEW', details: 'Session: A8F9 // Checksum: OK', color: 'cyan' },
      { hex: '0x04', event: 'CART_ADD', details: 'Item: Sneakers // QTY: 1', color: 'emerald' },
      { hex: '0x02', event: 'TRAFFIC_SPIKE', details: 'Source: Instagram // Rate: 50/s', color: 'amber' },
      { hex: '0x08', event: 'CHECKOUT_INIT', details: 'User: Guest // Cart Value: $120', color: 'indigo' },
      { hex: '0x0A', event: 'HEARTBEAT', details: 'Sync: 1.2 MB/s // Nominal', color: 'slate' }
    ];

    const interval = setInterval(() => {
      const template = mockEvents[Math.floor(Math.random() * mockEvents.length)];
      const newLog = { ...template, id: Date.now(), time: getCurrentTime() };
      setLogs(prev => [...prev, newLog]);
    }, 4500);
    return () => clearInterval(interval);
  }, []);

  const handleCommandSubmit = (e) => {
    e.preventDefault();
    if (!command.trim()) return;
    setLogs(prev => [...prev, { id: Date.now(), time: getCurrentTime(), hex: '0xFF', event: 'USR_OVRD', details: command, color: 'pink' }]);
    if (command.trim() === "/flush_cache") {
      setTimeout(() => setLogs(prev => [...prev, { id: Date.now(), time: getCurrentTime(), hex: '0x00', event: 'SYS_EXEC', details: 'Cache flushed. Memory reset.', color: 'slate' }]), 500);
    }
    setCommand("");
  };

  const handleActionDeploy = (cardId, actionText, commandHex) => {
    setDeployedActions(prev => ({ ...prev, [cardId]: true }));
    setLogs(prev => [
      ...prev, 
      { id: Date.now(), time: getCurrentTime(), hex: '0xDD', event: 'ACT_DEPLOY', details: actionText, color: 'emerald' },
      { id: Date.now()+1, time: getCurrentTime(), hex: commandHex.split('_')[0] || '0xDD', event: 'INJECT_PAYLD', details: `[${commandHex}] -> Live System`, color: 'cyan' }
    ]);
  };

  const handleSaveDraftPlay = (e, channelType) => {
    e.preventDefault();
    if (!draftPlay.title || !draftPlay.description) return;
    const formattedDiscount = draftPlay.discount.replace(/\D/g, '') || '0';     
    const newPlay = {
      id: `custom_${Date.now()}`, title: draftPlay.title, description: draftPlay.description,
      actionText: `Send via ${channelType.toUpperCase()}`, commandHex: `0x8A_${channelType.toUpperCase()}_${formattedDiscount}`,
      theme: getThemeConfig(channelType)
    };
    setCustomPlays(prev => [newPlay, ...prev]);
    setDraftPlay({ title: '', discount: '', description: '', channel: 'email' });
    setMarketingTab('dashboard');
    setLogs(prev => [...prev, { id: Date.now(), time: getCurrentTime(), hex: '0xFA', event: 'ASSET_FORG', details: `Saved Campaign: ${newPlay.title}`, color: 'indigo' }]);
  };

  const handleTabSwitch = (tab) => {
    setMarketingTab(tab);
    if (viewMode === 'telemetry') setViewMode('marketing');
  };

  // --- COMPONENT RENDERERS ---

  const renderLeftSidebar = () => (
    <div className="flex flex-col gap-1 py-6 px-4 h-full overflow-y-auto w-[320px] shrink-0" style={{ scrollbarWidth: 'none' }}>
      <SidebarItem icon={<LayoutDashboard size={18} />} label="Live Dashboard" active={marketingTab === 'dashboard' && !isDark} onClick={() => handleTabSwitch('dashboard')} isDark={isDark} />
      
      <div className={`text-[10px] font-semibold mt-5 mb-1.5 px-3 uppercase tracking-widest ${isDark ? 'text-slate-500' : 'text-slate-400'}`}>Growth Channels</div>
      <SidebarItem icon={<Mail size={18} />} label="Email Campaigns" active={marketingTab === 'email' && !isDark} onClick={() => handleTabSwitch('email')} isDark={isDark} colorTheme="indigo" />
      <SidebarItem icon={<MessageSquare size={18} />} label="SMS / Text" active={marketingTab === 'sms' && !isDark} onClick={() => handleTabSwitch('sms')} isDark={isDark} colorTheme="emerald" />
      <SidebarItem icon={<MonitorSmartphone size={18} />} label="In-App Overlays" active={marketingTab === 'in_app' && !isDark} onClick={() => handleTabSwitch('in_app')} isDark={isDark} colorTheme="sky" />
      <SidebarItem icon={<BellRing size={18} />} label="Push Notifications" active={marketingTab === 'push' && !isDark} onClick={() => handleTabSwitch('push')} isDark={isDark} colorTheme="rose" />

      <div className={`text-[10px] font-semibold mt-5 mb-1.5 px-3 uppercase tracking-widest ${isDark ? 'text-slate-500' : 'text-slate-400'}`}>Automations</div>
      <SidebarItem icon={<GitBranch size={18} />} label="Customer Journeys" active={marketingTab === 'journeys'} onClick={() => handleTabSwitch('journeys')} isDark={isDark} />
      <SidebarItem icon={<SplitSquareHorizontal size={18} />} label="A/B Testing" active={marketingTab === 'ab'} onClick={() => handleTabSwitch('ab')} isDark={isDark} />
      <SidebarItem icon={<FormInput size={18} />} label="Form Builder" active={marketingTab === 'forms'} onClick={() => handleTabSwitch('forms')} isDark={isDark} />

      <div className={`text-[10px] font-semibold mt-5 mb-1.5 px-3 uppercase tracking-widest ${isDark ? 'text-slate-500' : 'text-slate-400'}`}>Admin Tools</div>
      <SidebarItem icon={<BarChart3 size={18} />} label="Analytics" active={marketingTab === 'analytics'} onClick={() => handleTabSwitch('analytics')} isDark={isDark} />
      <SidebarItem icon={<Users size={18} />} label="Audience" active={marketingTab === 'audience'} onClick={() => handleTabSwitch('audience')} isDark={isDark} />
      <SidebarItem icon={<Settings2 size={18} />} label="Settings" active={marketingTab === 'settings'} onClick={() => handleTabSwitch('settings')} isDark={isDark} />
    </div>
  );

  const renderCenterContent = () => {
    if (isDark) {
      return (
        <div className="flex flex-col h-full gap-4 relative">
          <div className="flex-1 flex flex-col bg-slate-900/60 backdrop-blur-md border border-slate-800 rounded-2xl overflow-hidden shadow-xl">
            <div className="bg-slate-950/80 px-5 py-3.5 border-b border-slate-800 flex justify-between items-center z-10 shrink-0">
              <span className="text-[11px] font-semibold text-slate-400 uppercase tracking-widest flex items-center gap-2">
                <ChevronRight size={14} className="text-cyan-500" /> Live System Feed
              </span>
              <span className="flex h-2 w-2 relative">
                <span className="animate-ping absolute inline-flex h-full w-full rounded-full bg-cyan-400 opacity-75"></span>
                <span className="relative inline-flex rounded-full h-2 w-2 bg-cyan-500"></span>
              </span>
            </div>
            
            {/* The Telemetry Feed */}
            <div className="flex flex-col font-sans w-full h-full overflow-hidden">
              <div className="flex items-center gap-3 px-5 py-2.5 border-b border-slate-800 bg-slate-950/40 text-slate-500 font-semibold text-[10px] uppercase tracking-widest shrink-0">
                <span className="w-20">Time</span>
                <span className="w-40">Event</span>
                <span className="flex-1">Details</span>
              </div>
              <div className="flex-1 overflow-y-auto pb-4" style={{ scrollbarWidth: 'thin', scrollbarColor: '#1e293b transparent' }}>
                {[...logs].reverse().map((log) => {
                  const translation = translateEvent(log.hex, log.event);
                  return (
                    <div key={log.id} className="flex items-center gap-3 px-5 py-3 border-b border-slate-800/30 hover:bg-slate-800/40 transition-colors group animate-in fade-in slide-in-from-top-2 duration-300">
                      <span className="w-20 text-slate-500 font-mono text-[10px] shrink-0">{log.time}</span>
                      <div className="w-40 shrink-0">
                        <span className={`px-2.5 py-1 rounded-md text-[10px] font-semibold border flex items-center gap-1.5 w-fit ${getBadgeStyles(log.color, true)}`}>
                          {translation.label}
                        </span>
                      </div>
                      <span className="flex-1 text-slate-300 text-xs font-medium truncate group-hover:text-white transition-colors">
                        {log.details.replace(/\/\//g, '-')}
                      </span>
                    </div>
                  );
                })}
              </div>
            </div>
          </div>

          <form onSubmit={handleCommandSubmit} className="shrink-0 relative flex items-center w-full bg-slate-900/80 backdrop-blur-xl border border-slate-700/50 rounded-xl p-2 shadow-lg focus-within:border-cyan-500/50 transition-all">
            <div className="pl-3 pr-3 text-slate-500"><Terminal size={18} /></div>
            <input 
              type="text" value={command} onChange={(e) => setCommand(e.target.value)}
              placeholder="Enter system command (e.g., /flush_cache, /pause_campaigns)..."
              className="flex-1 bg-transparent border-none text-xs text-white placeholder:text-slate-500 focus:outline-none font-mono" spellCheck="false"
            />
            <button type="submit" disabled={!command.trim()} className="px-4 py-2 bg-cyan-600 hover:bg-cyan-500 disabled:bg-slate-800 text-white rounded-lg font-semibold text-xs transition-colors">
              Execute
            </button>
          </form>
        </div>
      );
    }

    // MARKETING VIEWS
    if (marketingTab === 'dashboard') {
      return (
        <div className="w-full flex flex-col gap-6 animate-in fade-in duration-300 pb-12 max-w-4xl mx-auto">
          <div className="bg-white border border-slate-200 rounded-2xl p-6 md:p-8 shadow-sm">
            <div className="flex items-center gap-2 mb-6">
              <Target size={18} className="text-slate-700" />
              <h3 className="text-sm font-semibold text-slate-900 uppercase tracking-widest">Active Arsenal</h3>
            </div>
            <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
              {customPlays.map(play => (
                <div key={play.id} className={`flex flex-col justify-between bg-white border ${deployedActions[play.id] ? 'border-emerald-300 bg-emerald-50/50' : 'border-slate-200 hover:border-slate-300'} rounded-xl p-5 shadow-sm transition-all duration-200`}>
                  <div>
                    <div className="flex justify-between items-center mb-2">
                      <h4 className={`text-sm font-semibold ${deployedActions[play.id] ? 'text-emerald-800' : 'text-slate-900'}`}>{play.title}</h4>
                      {deployedActions[play.id] ? <CheckCircle2 size={18} className="text-emerald-500" /> : <Tag size={18} className="text-slate-400" />}
                    </div>
                    <p className="text-xs text-slate-500 mb-5 leading-relaxed">{play.description}</p>
                  </div>
                  <button 
                    onClick={() => handleActionDeploy(play.id, play.actionText, play.commandHex)}
                    disabled={deployedActions[play.id]}
                    className={`w-full py-2.5 rounded-lg text-xs font-semibold transition-all flex justify-center items-center gap-2 mt-auto ${
                      deployedActions[play.id] ? 'bg-emerald-100 text-emerald-700 cursor-default' : `${play.theme.btnBg} text-white hover:opacity-90`
                    }`}
                  >
                    {deployedActions[play.id] ? 'Currently Active' : play.actionText}
                    {!deployedActions[play.id] && <Zap size={14} />}
                  </button>
                </div>
              ))}
            </div>
          </div>
        </div>
      );
    }

    // Dynamic Form for Channels
    const theme = getThemeConfig(marketingTab);
    const icons = { email: <Mail size={24}/>, sms: <MessageSquare size={24}/>, in_app: <MonitorSmartphone size={24}/>, push: <BellRing size={24}/> };
    const titles = { email: 'Email Broadcasts', sms: 'SMS Messaging', in_app: 'In-App Overlays', push: 'Push Notifications' };

    return (
      <div className={`w-full max-w-2xl mx-auto bg-white border border-slate-200 rounded-2xl p-6 md:p-8 shadow-sm animate-in fade-in duration-300 h-fit`}>
        <div className="flex items-center gap-4 mb-8">
          <div className={`p-3 ${theme.iconBg} ${theme.iconText} rounded-xl`}>{icons[marketingTab] || <Zap size={24}/>}</div>
          <div>
            <h2 className="text-lg font-semibold text-slate-900">{titles[marketingTab] || 'Campaign Builder'}</h2>
            <p className="text-xs font-medium text-slate-500 mt-0.5">Draft and deploy content dynamically.</p>
          </div>
        </div>

        <form onSubmit={(e) => handleSaveDraftPlay(e, marketingTab)} className="flex flex-col gap-5">
          <div>
            <label className="block text-[10px] font-semibold text-slate-500 uppercase tracking-widest mb-2">Campaign Name</label>
            <input 
              type="text" required value={draftPlay.title} onChange={e => setDraftPlay({...draftPlay, title: e.target.value, channel: marketingTab})}
              placeholder="e.g., Summer Flash Sale" 
              className={`w-full p-3 rounded-lg bg-slate-50 border border-slate-200 ${theme.focusRing} outline-none transition-all text-sm text-slate-800 font-medium`}
            />
          </div>
          <div className="grid grid-cols-2 gap-4">
            <div>
              <label className="block text-[10px] font-semibold text-slate-500 uppercase tracking-widest mb-2">Target Audience</label>
              <select className={`w-full p-3 rounded-lg bg-slate-50 border border-slate-200 ${theme.focusRing} outline-none transition-all text-sm text-slate-800 font-medium appearance-none`}>
                <option>All Subscribers</option><option>Recent Buyers</option><option>Cart Abandoners</option>
              </select>
            </div>
            <div>
              <label className="block text-[10px] font-semibold text-slate-500 uppercase tracking-widest mb-2">Discount Code</label>
              <input 
                type="text" value={draftPlay.discount} onChange={e => setDraftPlay({...draftPlay, discount: e.target.value})}
                placeholder="e.g., SAVE20" className={`w-full p-3 rounded-lg bg-slate-50 border border-slate-200 ${theme.focusRing} outline-none transition-all text-sm text-slate-800 font-medium uppercase`}
              />
            </div>
          </div>
          <div>
            <label className="block text-[10px] font-semibold text-slate-500 uppercase tracking-widest mb-2">Message Content</label>
            <textarea 
              rows={3} required value={draftPlay.description} onChange={e => setDraftPlay({...draftPlay, description: e.target.value})}
              placeholder="Type your content here..." 
              className={`w-full p-3 rounded-lg bg-slate-50 border border-slate-200 ${theme.focusRing} outline-none transition-all text-sm text-slate-800 resize-none font-medium`}
            />
          </div>
          <div className="flex gap-3 mt-4">
            <button type="button" className="flex-1 py-3 bg-white border border-slate-200 hover:bg-slate-50 text-slate-600 rounded-lg font-semibold text-sm transition-all shadow-sm">Save Draft</button>
            <button type="submit" className={`flex-[2] py-3 ${theme.btnBg} ${theme.btnHover} text-white rounded-lg font-semibold text-sm shadow-sm transition-all flex items-center justify-center gap-2`}>
              <Zap size={16} /> Broadcast Campaign
            </button>
          </div>
        </form>
      </div>
    );
  };

  const renderRightSidebar = () => {
    if (isDark) {
      return (
        <div className="flex flex-col gap-4 p-6 w-[320px] h-full overflow-y-auto shrink-0" style={{ scrollbarWidth: 'none' }}>
          <h2 className="text-[10px] font-semibold text-slate-500 uppercase tracking-widest mb-2">Live AI Triggers</h2>
          <DarkActionCard 
            id="abandon_1" icon={<ShieldAlert className="text-amber-400 w-5 h-5" />}
            title="Cart Abandonment Alert" description="A customer just left $120 in their cart. They have been inactive for 5 minutes."
            actionText="Send 10% Discount" commandHex="0x8A_DISC_10"
            isDeployed={deployedActions["abandon_1"]} onAction={handleActionDeploy}
            borderColor="border-amber-500/30"
          />
          <DarkActionCard 
            id="traffic_1" icon={<TrendingUp className="text-indigo-400 w-5 h-5" />}
            title="High Traffic Spike" description="We are seeing a sudden 50% increase in mobile visitors from Instagram."
            actionText="Optimize Website Speed" commandHex="0x9B_EDGE_OPT"
            isDeployed={deployedActions["traffic_1"]} onAction={handleActionDeploy}
            borderColor="border-indigo-500/30"
          />
        </div>
      );
    }

    if (marketingTab === 'dashboard') {
      return (
        <div className="flex flex-col gap-4 p-6 w-[320px] h-full overflow-y-auto shrink-0" style={{ scrollbarWidth: 'none' }}>
          <h2 className="text-[10px] font-semibold text-slate-400 uppercase tracking-widest mb-2">Live AI Suggestions</h2>
          <LightActionCard 
            id="abandon_1" tag="Smart Alert" title="Cart Abandonment"
            description="14 users left items in their cart. We drafted an email matching your brand to win them back."
            actionText="Send Recovery Emails" commandHex="0x8A_DISC_10"
            isDeployed={deployedActions["abandon_1"]} onAction={handleActionDeploy} theme={getThemeConfig('email')}
          />
          <LightActionCard 
            id="gen_ad_1" tag="Audience Spike" title="Trending: Sneakers"
            description="Views for Sneakers are up 300%. Launch a targeted In-App Overlay."
            actionText="Launch Overlay" commandHex="0x7C_AD_INJECT"
            isDeployed={deployedActions["gen_ad_1"]} onAction={handleActionDeploy} theme={getThemeConfig('in_app')}
          />
        </div>
      );
    }

    // Dynamic Device Preview for Channels
    const isMobile = marketingTab === 'sms' || marketingTab === 'push';
    const theme = getThemeConfig(marketingTab);

    return (
      <div className="flex flex-col w-[320px] h-full p-6 shrink-0 bg-slate-50 border-l border-slate-200">
        <h3 className="text-[10px] font-semibold text-slate-400 uppercase tracking-widest mb-6">Device Preview</h3>
        {isMobile ? (
          <div className="relative mx-auto w-[260px] h-[540px] bg-slate-900 rounded-[2.5rem] border-[8px] border-slate-800 shadow-xl overflow-hidden flex flex-col">
            <div className="absolute top-0 inset-x-0 h-5 bg-slate-800 rounded-b-lg w-28 mx-auto z-10"></div>
            <div className="flex-1 bg-slate-100 pt-10 px-4 pb-4">
              {marketingTab === 'push' && (
                <div className="bg-white/90 backdrop-blur-sm rounded-xl p-3 shadow-sm border border-slate-200/50 mt-4 animate-in slide-in-from-top-4">
                  <div className="flex items-center gap-2 mb-1.5">
                    <div className={`w-4 h-4 rounded ${theme.btnBg} flex items-center justify-center`}><BellRing size={10} className="text-white"/></div>
                    <span className="text-[10px] font-semibold text-slate-700">Store App</span>
                    <span className="text-[9px] text-slate-400 ml-auto">Now</span>
                  </div>
                  <h4 className="text-xs font-semibold text-slate-900">{draftPlay.title || "Campaign Headline"}</h4>
                  <p className="text-[10px] text-slate-600 leading-snug mt-0.5">{draftPlay.description || "Message content on lock screen."}</p>
                </div>
              )}
              {marketingTab === 'sms' && (
                <div className={`${theme.iconBg} rounded-xl rounded-tl-sm p-3 mt-4 w-[85%] shadow-sm animate-in fade-in`}>
                  <p className={`text-[11px] font-medium ${theme.iconText} leading-relaxed`}>
                    {draftPlay.title ? <span className="font-semibold">[{draftPlay.title}] </span> : ''}
                    {draftPlay.description || "Text message content renders here."}
                    {draftPlay.discount ? <span className="font-semibold"><br/><br/>Code {draftPlay.discount} at checkout.</span> : ''}
                  </p>
                </div>
              )}
            </div>
          </div>
        ) : (
          <div className="bg-white rounded-xl border border-slate-200 shadow-md overflow-hidden flex flex-col h-[400px]">
            <div className="bg-slate-100 border-b border-slate-200 px-3 py-2 flex items-center gap-1.5">
              <div className="w-2.5 h-2.5 rounded-full bg-slate-300"></div><div className="w-2.5 h-2.5 rounded-full bg-slate-300"></div><div className="w-2.5 h-2.5 rounded-full bg-slate-300"></div>
              <div className="ml-2 bg-white rounded flex-1 h-4 border border-slate-200"></div>
            </div>
            <div className="flex-1 bg-slate-50 p-4 relative overflow-hidden flex items-center justify-center">
              {marketingTab === 'email' && (
                <div className="w-full bg-white border border-slate-200 rounded-lg p-5 text-center shadow-sm">
                  <div className="w-10 h-10 bg-slate-100 rounded-lg mx-auto mb-3"></div>
                  <h4 className="text-sm font-semibold text-slate-900 mb-2">{draftPlay.title || "Headline"}</h4>
                  <p className="text-[10px] text-slate-500 mb-4">{draftPlay.description || "Email body preview."}</p>
                  <button className={`w-full py-2 rounded-md text-[10px] font-semibold text-white ${theme.btnBg}`}>Shop</button>
                </div>
              )}
              {marketingTab === 'in_app' && (
                <div className="absolute bottom-4 right-4 w-48 bg-white border border-slate-200 rounded-xl p-4 shadow-lg animate-in slide-in-from-bottom-4">
                  <div className={`w-6 h-6 rounded-full flex items-center justify-center mb-2 ${theme.iconBg} ${theme.iconText}`}><Zap size={12}/></div>
                  <h5 className="text-xs font-semibold text-slate-900 mb-1">{draftPlay.title || "Offer"}</h5>
                  <p className="text-[9px] text-slate-500 mb-3">{draftPlay.description || "Overlay copy here."}</p>
                  <button className={`w-full py-1.5 rounded-md text-[10px] font-semibold text-white ${theme.btnBg}`}>Claim</button>
                </div>
              )}
            </div>
          </div>
        )}
      </div>
    );
  };

  const renderTelemetryLens = (isCompact = false) => {
    const displayLogs = [...logs].reverse().slice(0, isCompact ? 15 : 100);
    return (
      <div className={`flex flex-col font-sans w-full ${isCompact ? 'h-full' : 'flex-1 overflow-hidden'}`}>
        <div className="flex items-center gap-3 px-4 py-3 border-b border-slate-800 bg-slate-950/80 text-slate-500 font-semibold text-[10px] uppercase tracking-widest shrink-0">
          <span className="w-20">Time</span>
          <span className="w-36">Event</span>
          <span className="flex-1">Details</span>
        </div>
        <div className={`flex-1 overflow-y-auto ${isCompact ? '' : 'p-2'}`} style={{ scrollbarWidth: 'thin', scrollbarColor: '#1e293b transparent' }}>
          {displayLogs.map((log) => {
            const translation = translateEvent(log.hex, log.event);
            return (
              <div key={log.id} className="flex items-center gap-3 px-4 py-3 border-b border-slate-800/30 hover:bg-slate-800/40 transition-colors group animate-in fade-in slide-in-from-top-2 duration-300">
                <span className="w-20 text-slate-500 font-mono text-[10px] shrink-0">{log.time}</span>
                <div className="w-36 shrink-0">
                  <span className={`px-2 py-1.5 rounded-md text-[10px] font-semibold border flex items-center gap-1.5 w-fit ${getBadgeStyles(log.color, true)}`}>
                    {translation.label}
                  </span>
                </div>
                <span className="flex-1 text-slate-300 text-[11px] md:text-xs font-medium truncate group-hover:text-white transition-colors">
                  {log.details.replace(/\/\//g, '-')}
                </span>
              </div>
            );
          })}
        </div>
      </div>
    );
  };

  return (
    <div className={`flex flex-col h-screen w-full font-sans transition-colors duration-500 overflow-hidden ${isDark ? 'bg-slate-950 text-slate-200' : 'bg-slate-50 text-slate-900'}`}>
      
      {/* --- UNIFIED HEADER --- */}
      <header className={`h-16 flex items-center border-b shrink-0 transition-colors duration-500 ${isDark ? 'bg-slate-900/50 border-slate-800' : 'bg-white border-slate-200'}`}>
        
        {/* Header Left (Matches Sidebar Width) */}
        <div className={`flex items-center gap-3 h-full px-5 transition-all duration-300 overflow-hidden ${isLeftOpen ? 'w-[320px]' : 'w-0 px-0 opacity-0'} ${isDark ? 'border-slate-800 border-r' : 'border-slate-200 border-r'}`}>
          <div className={`w-8 h-8 rounded-lg flex items-center justify-center shrink-0 ${isDark ? 'bg-cyan-500/20 text-cyan-400' : 'bg-indigo-100 text-indigo-600'}`}>
            <Activity size={18} />
          </div>
          <span className={`font-semibold text-sm whitespace-nowrap tracking-wide ${isDark ? 'text-white' : 'text-slate-900'}`}>
            GaugeData
          </span>
        </div>

        {/* Header Center (Toggle) */}
        <div className="flex-1 flex justify-center items-center px-4">
          <div className={`flex p-1 rounded-xl border shadow-sm ${isDark ? 'bg-slate-950 border-slate-800' : 'bg-slate-100/50 border-slate-200'}`}>
            <button 
              onClick={() => setViewMode('telemetry')}
              className={`flex items-center gap-2 px-4 py-2 rounded-lg text-xs font-semibold transition-all tracking-wide ${
                isDark ? 'bg-slate-800 text-cyan-400 shadow-sm' : 'text-slate-500 hover:text-slate-700'
              }`}
            >
              <Terminal size={14} /> Telemetry
            </button>
            <button 
              onClick={() => setViewMode('marketing')}
              className={`flex items-center gap-2 px-4 py-2 rounded-lg text-xs font-semibold transition-all tracking-wide ${
                !isDark ? 'bg-white text-indigo-600 shadow-sm' : 'text-slate-500 hover:text-slate-700'
              }`}
            >
              <Megaphone size={14} /> Marketing
            </button>
          </div>
        </div>

        {/* Header Right (Matches Right Sidebar Width) */}
        <div className={`flex items-center justify-end gap-4 h-full px-5 transition-all duration-300 overflow-hidden ${isRightOpen ? 'w-[320px]' : 'w-0 px-0 opacity-0'} ${isDark ? 'border-slate-800 border-l' : 'border-slate-200 border-l'}`}>
          <div className="flex flex-col items-end whitespace-nowrap">
            <span className={`text-[10px] font-semibold uppercase tracking-widest ${isDark ? 'text-slate-500' : 'text-slate-400'}`}>Status</span>
            <span className="text-[11px] text-emerald-500 flex items-center gap-1.5 font-medium"><div className="w-1.5 h-1.5 rounded-full bg-emerald-500 animate-pulse"></div> Nominal</span>
          </div>
          <button className={`p-2 rounded-full border transition-colors ${isDark ? 'bg-slate-800 border-slate-700 text-slate-400 hover:text-white' : 'bg-white border-slate-200 text-slate-500 hover:text-slate-800'}`}><BellRing size={16}/></button>
          <button className={`p-2 rounded-full border transition-colors ${isDark ? 'bg-slate-800 border-slate-700 text-slate-400 hover:text-white' : 'bg-white border-slate-200 text-slate-500 hover:text-slate-800'}`}><Users size={16}/></button>
        </div>
      </header>

      {/* --- 3-COLUMN BODY --- */}
      <div className="flex-1 flex overflow-hidden relative">
        
        {/* Left Sidebar */}
        <aside className={`relative flex flex-col h-full transition-all duration-300 overflow-hidden ${isLeftOpen ? 'w-[320px]' : 'w-0 opacity-0'} ${isDark ? 'bg-slate-900/30 border-slate-800 border-r' : 'bg-slate-50 border-slate-200 border-r'}`}>
          {renderLeftSidebar()}
        </aside>

        {/* Center Workspace */}
        <main className={`flex-1 flex flex-col min-w-0 relative h-full transition-colors duration-500 ${isDark ? 'bg-slate-950' : 'bg-white'}`}>
          
          {/* Collapse/Expand Toggles (Anchored exactly on the borders) */}
          <button 
            onClick={() => setIsLeftOpen(!isLeftOpen)}
            className={`absolute top-1/2 -translate-y-1/2 -left-3 w-6 h-6 rounded-full border flex items-center justify-center cursor-pointer transition-colors z-50 shadow-sm ${
              isDark ? 'bg-slate-800 border-slate-700 text-slate-400 hover:text-white' : 'bg-white border-slate-200 text-slate-400 hover:text-slate-700 hover:bg-slate-50'
            }`}
          >
            {isLeftOpen ? <ChevronLeft size={14} /> : <ChevronRight size={14} />}
          </button>

          <button 
            onClick={() => setIsRightOpen(!isRightOpen)}
            className={`absolute top-1/2 -translate-y-1/2 -right-3 w-6 h-6 rounded-full border flex items-center justify-center cursor-pointer transition-colors z-50 shadow-sm ${
              isDark ? 'bg-slate-800 border-slate-700 text-slate-400 hover:text-white' : 'bg-white border-slate-200 text-slate-400 hover:text-slate-700 hover:bg-slate-50'
            }`}
          >
            {isRightOpen ? <ChevronRight size={14} /> : <ChevronLeft size={14} />}
          </button>

          {/* Center Content Scrollable Area */}
          <div className="flex-1 overflow-y-auto p-6 md:p-8">
            {renderCenterContent()}
          </div>

          {/* Floating Mini-Lens (Marketing Mode Only) */}
          {!isDark && (
            <div className={`fixed bottom-6 z-50 transition-all duration-300 bg-slate-950/95 backdrop-blur-xl border border-slate-800 shadow-[0_10_40px_rgba(0,0,0,0.3)] overflow-hidden flex flex-col ${isLensExpanded ? 'w-[32rem] h-[24rem] rounded-2xl' : 'w-72 h-[120px] rounded-xl'} ${isRightOpen ? 'right-[344px]' : 'right-6'}`}>
              <div onClick={() => setIsLensExpanded(!isLensExpanded)} className="flex items-center justify-between px-4 py-3 border-b border-slate-800 bg-slate-900/80 cursor-pointer hover:bg-slate-800 transition-colors shrink-0">
                <div className="flex items-center gap-3">
                  <Activity size={14} className="text-cyan-500" />
                  <div className="flex flex-col">
                    <span className="text-[10px] font-semibold text-slate-300 uppercase tracking-widest flex items-center gap-2">
                      Live Telemetry <span className="flex h-1.5 w-1.5 relative"><span className="animate-ping absolute inline-flex h-full w-full rounded-full bg-cyan-400 opacity-75"></span><span className="relative inline-flex rounded-full h-1.5 w-1.5 bg-cyan-500"></span></span>
                    </span>
                    {isLensExpanded && <span className="text-[9px] text-slate-500 font-mono tracking-tight mt-0.5">SYS.PIPE_ACTIVE // &lt; 1.2ms</span>}
                  </div>
                </div>
                <button className="text-slate-500 hover:text-cyan-400">{isLensExpanded ? <Minimize2 size={14} /> : <Maximize2 size={14} />}</button>
              </div>
              <div className={`flex-1 overflow-hidden ${isLensExpanded ? '' : 'p-3'}`}>
                {isLensExpanded ? renderTelemetryLens(true) : (
                  <div className="font-sans text-[10px] text-slate-400 flex flex-col justify-end min-h-full font-medium">
                    {[...logs].reverse().slice(0, 3).map((log) => (
                      <div key={log.id} className="flex gap-2 items-center opacity-90 mb-1.5 truncate">
                        <span className={`px-1.5 py-0.5 rounded text-[8px] font-semibold uppercase border flex items-center shrink-0 ${getBadgeStyles(log.color, true)}`}>{translateEvent(log.hex, log.event).label}</span>
                        <span className="truncate">{log.details.replace(/\/\//g, '-')}</span>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            </div>
          )}
        </main>

        {/* Right Sidebar */}
        <aside className={`relative flex flex-col h-full transition-all duration-300 overflow-hidden ${isRightOpen ? 'w-[320px]' : 'w-0 opacity-0'} ${isDark ? 'bg-slate-900/30 border-slate-800 border-l' : 'bg-slate-50 border-slate-200 border-l'}`}>
          {renderRightSidebar()}
        </aside>

      </div>
    </div>
  );
}

// --- MICRO COMPONENTS ---

function SidebarItem({ icon, label, active, onClick, isDark, colorTheme = 'indigo' }) {
  const lightThemes = {
    indigo: 'bg-indigo-50 text-indigo-700', emerald: 'bg-emerald-50 text-emerald-700',
    sky: 'bg-sky-50 text-sky-700', rose: 'bg-rose-50 text-rose-700', slate: 'bg-slate-100 text-slate-800'
  };
  
  if (isDark) {
    return (
      <button onClick={onClick} className={`flex items-center gap-3 w-full px-3 py-2.5 rounded-lg text-sm transition-colors ${active ? 'bg-slate-800 text-white font-semibold' : 'text-slate-400 hover:bg-slate-800/50 hover:text-slate-200 font-medium'}`}>
        <span className={active ? 'text-cyan-400' : 'text-slate-500'}>{icon}</span>{label}
      </button>
    );
  }

  return (
    <button onClick={onClick} className={`flex items-center gap-3 w-full px-3 py-2.5 rounded-lg text-sm transition-colors ${active ? `font-semibold ${lightThemes[colorTheme]}` : 'font-medium text-slate-600 hover:bg-slate-100 hover:text-slate-900'}`}>
      <span className={active ? '' : 'text-slate-400'}>{icon}</span>{label}
    </button>
  );
}

function DarkActionCard({ id, icon, title, description, actionText, commandHex, isDeployed, onAction, borderColor }) {
  return (
    <div className={`flex flex-col bg-slate-900/40 backdrop-blur-sm border ${isDeployed ? 'border-green-500/30' : borderColor} rounded-xl p-4 shadow-sm transition-all hover:bg-slate-800/80 shrink-0`}>
      <div className="flex items-center gap-3 mb-2">
        <div className="p-1.5 bg-slate-950 rounded-md border border-slate-800">{isDeployed ? <CheckCircle2 className="text-green-500 w-4 h-4" /> : icon}</div>
        <h3 className="text-xs font-semibold text-slate-200">{title}</h3>
      </div>
      <p className="text-[11px] text-slate-400 font-medium leading-relaxed mb-4">{description}</p>
      <button onClick={() => onAction(id, actionText, commandHex)} disabled={isDeployed} className={`w-full py-2 rounded-lg text-[11px] font-semibold transition-all flex justify-center items-center gap-1.5 mt-auto ${isDeployed ? 'bg-green-500/10 text-green-400 border border-green-500/20 cursor-default' : 'bg-slate-800 text-slate-200 hover:bg-slate-700 border border-slate-700'}`}>
        {isDeployed ? 'Action Sent' : actionText}{!isDeployed && <Zap size={10} />}
      </button>
    </div>
  );
}

function LightActionCard({ id, tag, title, description, actionText, commandHex, isDeployed, onAction, theme }) {
  return (
    <div className={`bg-white border ${isDeployed ? 'border-emerald-200' : 'border-slate-200'} rounded-xl p-5 shadow-sm transition-all duration-300 hover:shadow-md`}>
      <div className="flex justify-between mb-3">
        <span className={`inline-block px-2 py-1 rounded text-[9px] font-semibold uppercase tracking-widest ${isDeployed ? 'bg-emerald-50 text-emerald-700' : `${theme.iconBg} ${theme.iconText}`}`}>{isDeployed ? 'Deployed' : tag}</span>
        {isDeployed ? <CheckCircle2 size={18} className="text-emerald-500"/> : <Zap size={18} className={theme.iconText}/>}
      </div>
      <h3 className="text-sm font-semibold text-slate-900 mb-1">{title}</h3>
      <p className="text-xs font-medium text-slate-500 leading-relaxed mb-5">{description}</p>
      <button onClick={() => onAction(id, actionText, commandHex)} disabled={isDeployed} className={`w-full py-2 rounded-lg text-xs font-semibold transition-all flex justify-center items-center gap-1.5 ${isDeployed ? 'bg-emerald-50 text-emerald-600 border border-emerald-100 cursor-default' : `${theme.btnBg} text-white shadow-sm ${theme.btnHover}`}`}>
        {isDeployed ? 'Active on Live Site' : actionText}{!isDeployed && <ArrowRight size={14} />}
      </button>
    </div>
  );
}
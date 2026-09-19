// Extracted from vmcreativepro/SiteFlow-Studio (src/App.tsx, lines 1619-1936) on 2026-09-11.
// The block renderer + inspector controls, kept as the starting point for the
// standalone's on-site message composer. Not wired to anything yet -- reference only.

const RenderNode: React.FC<RenderNodeProps> = ({ node, selectedId, onSelect, onDelete, isPreviewMode = false }) => {
  const isSelected = !isPreviewMode && selectedId === node.instanceId;
  const handleNodeClick = (e: React.MouseEvent) => { 
      if (isPreviewMode) return;
      e.stopPropagation(); 
      const rect = e.currentTarget.getBoundingClientRect();
      onSelect(node.instanceId, rect); 
  };

  return (
    <div 
      onClick={handleNodeClick} 
      style={{ ...node.styles, position: 'relative', boxSizing: 'border-box' }} 
      className={`transition-all border ${
        isPreviewMode 
          ? 'border-transparent' 
          : isSelected 
            ? 'border-indigo-500/50 bg-indigo-500/[0.01]' 
            : 'border-transparent hover:border-black/5'
      }`}
    >
      {isSelected && !isPreviewMode && (
        <div className="absolute -bottom-3 left-2 z-20 bg-[#454545] text-[#f4f4f4] text-[8px] px-1.5 py-0.5 border border-white/10 flex items-center gap-1.5 uppercase tracking-wider shadow-xl rounded-none pointer-events-auto">
          {node.name}
          <button onClick={(e) => { e.stopPropagation(); onDelete(node.instanceId); }} className="hover:text-red-400 ml-1 border-l border-white/10 pl-1.5 font-normal"><Trash2 size={10}/></button>
        </div>
      )}

      {node.id === 'heading' && <h1 style={{ margin: 0, padding: 0, fontSize: 'inherit', color: 'inherit', textAlign: 'inherit', lineHeight: 'inherit', fontWeight: 'inherit', textDecoration: 'inherit' }}>{node.content?.text ?? 'Heading'}</h1>}
      {node.id === 'paragraph' && <p style={{ margin: 0, padding: 0, fontSize: 'inherit', color: 'inherit', textAlign: 'inherit', lineHeight: 'inherit', fontWeight: 'inherit', textDecoration: 'inherit' }}>{node.content?.text ?? 'Sentence case content follows technical rules.'}</p>}
      {node.id === 'button' && <button style={{ ...node.styles }}>{node.content?.text ?? 'Button'}</button>}
      {node.id === 'coffee' && <button style={{ ...node.styles }}>{node.content?.text ?? 'Buy me a coffee'}</button>}
      {node.id === 'text-block' && <span style={{ fontSize: 'inherit', color: 'inherit', fontWeight: 'inherit', textDecoration: 'inherit' }}>{node.content?.text ?? 'Text block'}</span>}
      {node.id === 'image' && <img src={node.content?.url ?? ''} style={{ width: '100%', height: 'auto', display: 'block' }} alt="" />}
      {node.id === 'video' && <div style={{ ...node.styles, display: 'flex', itemsCenter: 'center', justifyContent: 'center' }}><Play size={32} opacity={0.2}/></div>}
      {node.id === 'input' && <input placeholder={node.content?.placeholder ?? 'Type here...'} style={{ ...node.styles, width: '100%' }} readOnly />}
      {node.id === 'checkbox' && <input type="checkbox" style={{ ...node.styles }} readOnly />}
      
      {node.children && node.children.map((child: any) => <RenderNode key={child.instanceId} node={child} selectedId={selectedId} onSelect={onSelect} onDelete={onDelete} isPreviewMode={isPreviewMode} />)}
      {node.isContainer && (!node.children || node.children.length === 0) && (
        <div className={`border border-dashed py-4 text-[9px] text-center uppercase tracking-[0.2em] pointer-events-none font-normal ${
          isPreviewMode ? 'border-transparent text-transparent opacity-0 h-0 p-0 overflow-hidden' : 'border-slate-200 text-slate-300'
        }`}>Empty {node.name}</div>
      )}
    </div>
  );
};

// Helper to find all descendant IDs for a node
const getAllDescendantIds = (node: any): any[] => {
    let ids = [node.instanceId];
    if (node.children) {
        node.children.forEach((child: any) => {
            ids = [...ids, ...getAllDescendantIds(child)];
        });
    }
    return ids;
};

interface NavigatorItemProps {
  node: any;
  depth: number;
  selectedId: string | null;
  onSelect: (id: string) => void;
  collapsedIds: Set<any>;
  onToggle: (id: any) => void;
  onShowMenu: (node: any, pos: {x: number, y: number}) => void;
  draggedNodeId: string | null;
  setDraggedNodeId: (id: string | null) => void;
  dropTarget: { id: string; position: 'before' | 'after' | 'inside' } | null;
  setDropTarget: (val: { id: string; position: 'before' | 'after' | 'inside' } | null) => void;
  onReorder: (sourceId: string, targetId: string, position: 'before' | 'after' | 'inside') => void;
  onMoveDirection: (id: string, direction: 'up' | 'down') => void;
}

const NavigatorItem: React.FC<NavigatorItemProps> = ({ 
  node, depth, selectedId, onSelect, collapsedIds, onToggle, onShowMenu,
  draggedNodeId, setDraggedNodeId, dropTarget, setDropTarget, onReorder, onMoveDirection
}) => {
    const hasChildren = node.children && node.children.length > 0;
    const isCollapsed = collapsedIds.has(node.instanceId);
    const isSelected = selectedId === node.instanceId;
    const timerRef = useRef<any>(null);

    const isDraggingThis = draggedNodeId === node.instanceId;
    const isDropTargetThis = dropTarget?.id === node.instanceId && !isDraggingThis;
    const isDropTargetBefore = isDropTargetThis && dropTarget?.position === 'before';
    const isDropTargetAfter = isDropTargetThis && dropTarget?.position === 'after';
    const isDropTargetInside = isDropTargetThis && dropTarget?.position === 'inside';

    const handleMouseDown = (e: React.MouseEvent) => {
        if (!hasChildren) return;
        const rect = e.currentTarget.getBoundingClientRect();
        timerRef.current = setTimeout(() => {
            onShowMenu(node, { x: rect.left + 20, y: rect.top });
        }, 500);
    };

    const handleMouseUp = () => {
        if (timerRef.current) {
            clearTimeout(timerRef.current);
            timerRef.current = null;
        }
    };

    return (
        <div>
            <div 
                draggable
                onDragStart={(e) => {
                    e.stopPropagation();
                    e.dataTransfer.setData('text/plain', node.instanceId);
                    e.dataTransfer.effectAllowed = 'move';
                    setDraggedNodeId(node.instanceId);
                }}
                onDragEnd={(e) => {
                    e.stopPropagation();
                    setDraggedNodeId(null);
                    setDropTarget(null);
                }}
                onDragOver={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    if (!draggedNodeId || draggedNodeId === node.instanceId) return;

                    const rect = e.currentTarget.getBoundingClientRect();
                    const offsetY = e.clientY - rect.top;
                    const height = rect.height;

                    let position: 'before' | 'after' | 'inside' = 'after';
                    if (offsetY < height * 0.3) {
                        position = 'before';
                    } else if (offsetY > height * 0.7) {
                        position = 'after';
                    } else {
                        position = (node.isContainer || (node.children && node.children.length >= 0)) ? 'inside' : 'after';
                    }

                    setDropTarget({ id: node.instanceId, position });
                }}
                onDragLeave={(e) => {
                    e.stopPropagation();
                    if (dropTarget?.id === node.instanceId) {
                        setDropTarget(null);
                    }
                }}
                onDrop={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    const sourceId = draggedNodeId || e.dataTransfer.getData('text/plain');
                    if (sourceId && dropTarget) {
                        onReorder(sourceId, dropTarget.id, dropTarget.position);
                    }
                    setDraggedNodeId(null);
                    setDropTarget(null);
                }}
                className={`group/nav-item relative flex items-center justify-between py-1 px-2 rounded-sm cursor-pointer mb-0.5 transition-all select-none ${
                    isDraggingThis ? 'opacity-30 border border-dashed border-indigo-400 bg-indigo-500/10' :
                    isSelected ? 'bg-[#0055FF] text-white shadow-sm' : 'text-[#999] hover:bg-white/5 hover:text-[#f4f4f4]'
                } ${
                    isDropTargetBefore ? 'border-t-2 border-indigo-500 bg-indigo-500/10' : ''
                } ${
                    isDropTargetAfter ? 'border-b-2 border-indigo-500 bg-indigo-500/10' : ''
                } ${
                    isDropTargetInside ? 'bg-indigo-500/20 border border-indigo-500/50 text-white' : ''
                }`}
                style={{ paddingLeft: `${depth * 12 + 6}px` }}
                onClick={(e) => { e.stopPropagation(); onSelect(node.instanceId); }}
            >
                <div className="flex items-center gap-1 min-w-0 flex-1 truncate">
                    <GripVertical size={11} className="text-[#666] group-hover/nav-item:text-[#ccc] shrink-0 cursor-grab active:cursor-grabbing opacity-0 group-hover/nav-item:opacity-100 transition-opacity" />
                    
                    <div 
                        className="p-0.5 cursor-pointer opacity-70 hover:opacity-100 relative shrink-0"
                        onClick={(e) => { 
                            if (!timerRef.current) {
                                e.stopPropagation(); 
                                onToggle(node.instanceId); 
                            }
                        }}
                        onMouseDown={handleMouseDown}
                        onMouseUp={handleMouseUp}
                        onMouseLeave={handleMouseUp}
                    >
                        {hasChildren ? (
                            <ChevronDown size={10} className={`transition-transform duration-150 ${isCollapsed ? '-rotate-90' : ''}`} />
                        ) : <div className="w-2.5" />}
                    </div>
                    
                    <div className="mr-1 opacity-80 scale-90 shrink-0">{node.icon || <Box size={14}/>}</div>
                    <span className="text-[11px] truncate">{node.name}</span>
                </div>

                <div className="flex items-center gap-0.5 opacity-0 group-hover/nav-item:opacity-100 transition-opacity shrink-0 ml-1">
                    <button 
                        onClick={(e) => { e.stopPropagation(); onMoveDirection(node.instanceId, 'up'); }}
                        className="p-1 hover:bg-white/20 rounded-xs text-[#aaa] hover:text-white transition-colors"
                        title="Move Up"
                    >
                        <ChevronUp size={11} />
                    </button>
                    <button 
                        onClick={(e) => { e.stopPropagation(); onMoveDirection(node.instanceId, 'down'); }}
                        className="p-1 hover:bg-white/20 rounded-xs text-[#aaa] hover:text-white transition-colors"
                        title="Move Down"
                    >
                        <ChevronDown size={11} />
                    </button>
                </div>
            </div>
            
            {hasChildren && !isCollapsed && (
                <div>
                    {node.children.map((child: any) => (
                        <NavigatorItem 
                            key={child.instanceId} 
                            node={child} 
                            depth={depth + 1} 
                            selectedId={selectedId} 
                            onSelect={onSelect} 
                            collapsedIds={collapsedIds} 
                            onToggle={onToggle}
                            onShowMenu={onShowMenu}
                            draggedNodeId={draggedNodeId}
                            setDraggedNodeId={setDraggedNodeId}
                            dropTarget={dropTarget}
                            setDropTarget={setDropTarget}
                            onReorder={onReorder}
                            onMoveDirection={onMoveDirection}
                        />
                    ))}
                </div>
            )}
        </div>
    );
};

// --- INSPECTOR COMPONENTS ---

const InspectorSection = ({ title, isOpen, onToggle, children, onAdd = undefined }: { title: string, isOpen: boolean, onToggle: () => void, children: React.ReactNode, onAdd?: () => void }) => (
    <div className="border-b border-white/5">
        <div className="flex items-center justify-between p-3 cursor-pointer hover:bg-white/[0.02]" onClick={onToggle}>
            <h4 className="text-[11px] font-bold text-[#d1d1d1] uppercase tracking-wider">{title}</h4>
            <div className="flex items-center gap-2">
                {onAdd && <button onClick={(e) => { e.stopPropagation(); onAdd(); }} className="opacity-50 hover:opacity-100" title="Add Swatch"><Plus size={12}/></button>}
                <ChevronRight size={12} className={`opacity-30 transition-transform duration-200 ${isOpen ? 'rotate-90' : ''}`} />
            </div>
        </div>
        {isOpen && <div className="px-3 pb-4">{children}</div>}
    </div>
);

const PropertyRow = ({ label, children, half = false }: { label: string, children: React.ReactNode, half?: boolean }) => (
    <div className={`flex items-center justify-between mb-2 ${half ? 'w-[48%]' : 'w-full'}`}>
        <label className="text-[10px] text-[#999] font-normal cursor-default">{label}</label>
        <div className="w-[60%] flex justify-end">{children}</div>
    </div>
);

const TextInput = ({ value, onChange, unit = undefined, className = '' }: { value: any, onChange: (val: string) => void, unit?: string, className?: string }) => (
    <div className={`flex items-center bg-[#1a1a1a] border border-white/10 rounded-sm px-1.5 py-1 focus-within:border-indigo-500/50 transition-colors ${className}`}>
        <input className="w-full bg-transparent text-[11px] text-[#eee] outline-none font-mono" value={value} onChange={(e) => onChange(e.target.value)} />
        {unit && <span className="text-[9px] text-[#555] ml-1 uppercase">{unit}</span>}
    </div>
);

const ColorInput = ({ value, onChange }: { value: string, onChange: (val: string) => void }) => {
    const pickerVal = value && value.startsWith('#') && (value.length === 7 || value.length === 4) 
        ? (value.length === 4 ? `#${value[1]}${value[1]}${value[2]}${value[2]}${value[3]}${value[3]}` : value) 
        : '#2b2b2b';
    return (
        <div className="flex items-center gap-2 w-full">
            <div className="w-4 h-4 rounded-sm border border-white/20 shrink-0 relative overflow-hidden cursor-pointer shadow-sm" style={{ backgroundColor: value }}>
                <input 
                    type="color" 
                    value={pickerVal} 
                    onChange={e => onChange(e.target.value)} 
                    className="absolute inset-0 opacity-0 cursor-pointer w-full h-full"
                    title="Pick color"
                />
            </div>
            <div className="flex-1 flex items-center bg-[#1a1a1a] border border-white/10 rounded-sm px-1.5 py-1">
                <input className="w-full bg-transparent text-[11px] text-[#eee] outline-none font-mono" value={value} onChange={(e) => onChange(e.target.value)} placeholder="transparent / #hex" />
            </div>
        </div>
    );
};

const ToggleGroup = ({ options, value, onChange }: { options: any[], value: any, onChange: (val: any) => void }) => (
    <div className="flex bg-[#1a1a1a] p-0.5 rounded-sm border border-white/5 w-full">
        {options.map(opt => (
            <button 
                key={opt.value} 
                onClick={() => onChange(opt.value)}
                className={`flex-1 flex items-center justify-center py-1 rounded-sm transition-all ${value === opt.value ? 'bg-[#333] text-white shadow-sm' : 'text-[#666] hover:text-[#999]'}`}
                title={opt.label}
            >
                {opt.icon || <span className="text-[10px] uppercase font-bold">{opt.label}</span>}
            </button>
        ))}
    </div>
);

const SelectInput = ({ value, options, onChange }: { value: any, options: any[], onChange: (val: string) => void }) => (
    <div className="relative w-full">
        <select 
            value={value} 
            onChange={(e) => onChange(e.target.value)}
            className="w-full bg-[#1a1a1a] border border-white/10 text-[#eee] text-[11px] py-1 px-2 rounded-sm outline-none appearance-none cursor-pointer"
        >
            {options.map(opt => <option key={opt.value} value={opt.value}>{opt.label}</option>)}
        </select>
        <ChevronDown size={10} className="absolute right-2 top-1/2 -translate-y-1/2 text-[#666] pointer-events-none" />
    </div>
);

// --- MAIN APPLICATION ---


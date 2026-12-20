import { motion } from "framer-motion";
import { Search, X, type LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import "../styles/panels.css";

export function Panel({ title, icon: Icon, onClose, actions, children, nav, heading, tools }: {
  title: string; icon: LucideIcon; onClose: () => void; actions?: ReactNode; children: ReactNode;
  nav?: ReactNode; heading?: string; tools?: ReactNode;
}) {
  return <motion.aside aria-label={title} className="zp" initial={{ opacity: 0 }} animate={{ opacity: 1 }}
    exit={{ opacity: 0 }} transition={{ duration: 0.11 }}>
    <div className="zp-workspace">
      <div className="zp-rail">
        <header className="zp-head"><Icon size={19} /><h2>{title}</h2></header>
        {nav}
      </div>
      <div className="zp-main">
        <header className="zp-top">
          {heading && <h2>{heading}</h2>}
          {tools}
          {actions}
          <button className="zp-icon zp-close" onClick={onClose} title={"Close " + title + " (Esc)"} aria-label={"Close " + title}><X /></button>
        </header>
        {children}
      </div>
    </div>
  </motion.aside>;
}

export function Filter({ value, set, label }: {value: string; set: (text: string) => void; label: string}) {
  return <div className="zp-search"><Search size={16}/>
    <input aria-label={label} placeholder={label} value={value} onChange={e => set(e.target.value)}
      onKeyDown={e => { if (e.key === "Escape" && value) { e.stopPropagation(); set(""); } }} />
    {value && <button className="zp-icon" aria-label="Clear search" onClick={() => set("")}><X /></button>}
  </div>;
}

export function Switch({ label, checked, toggle, hint, disabled }: {
  label: string; checked: boolean; toggle: () => void; hint?: string; disabled?: boolean;
}) {
  return <button className="zp-line zp-switch" role="switch" aria-checked={checked} aria-label={label}
    onClick={toggle} disabled={disabled}>
    <span className="zp-grow">{label}{hint && <small>{hint}</small>}</span><i />
  </button>;
}

export function Empty({ icon: Icon, children }: {icon: LucideIcon; children: ReactNode}) {
  return <div className="zp-empty"><Icon size={28} strokeWidth={1.6}/>{children}</div>;
}

import React, { useState } from "react";
import { ImagePlus, Plus, Trash2 } from "lucide-react";
import {
  defaultSkinChainForBone,
  MANNEQUIN_BONE_OPTIONS,
} from "../rigMannequinUtils";
import type { RigActorSpec } from "../rigStudioUtils";

export interface MannequinSidebarProps {
  primaryActor: RigActorSpec;
  statusMsg: string | null;
  errorMsg: string | null;
  onToggleHideBody: (checked: boolean) => void;
  onAddPointer: (id: string, bone: string) => void;
  onRemovePointer: (id: string) => void;
  onAddAttachment: (target: string, image: string, sizeMeters: number, flexSkin: boolean) => void;
  onRemoveAttachment: (id: string) => void;
}

export const MannequinSidebar: React.FC<MannequinSidebarProps> = ({
  primaryActor,
  statusMsg,
  errorMsg,
  onToggleHideBody,
  onAddPointer,
  onRemovePointer,
  onAddAttachment,
  onRemoveAttachment,
}) => {
  const [newPtrId, setNewPtrId] = useState("");
  const [newPtrBone, setNewPtrBone] = useState("Head");
  const [attTarget, setAttTarget] = useState("Head");
  const [attImage, setAttImage] = useState("");
  const [attSize, setAttSize] = useState("0.55");
  const [attFlexSkin, setAttFlexSkin] = useState(false);

  const targetChoices: Array<{ id: string; label: string }> = [
    ...MANNEQUIN_BONE_OPTIONS,
    ...(primaryActor.pointers ?? []).map((p) => ({
      id: p.id,
      label: `Pointer: ${p.label || p.id}`,
    })),
  ];

  const handlePointerSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (!newPtrId.trim()) return;
    onAddPointer(newPtrId, newPtrBone);
    setNewPtrId("");
  };

  const handleAttachmentSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (!attImage.trim()) return;
    const sz = Math.max(0.1, Math.min(3.0, Number(attSize) || 0.55));
    onAddAttachment(attTarget, attImage.trim(), sz, attFlexSkin);
    setAttImage("");
  };

  const skinChain = defaultSkinChainForBone(attTarget);

  return (
    <div className="lg:col-span-5 flex flex-col gap-3 p-3 overflow-y-auto bg-[var(--bg-panel)]">
      {/* Hide mannequin body toggle for pure LLM character artwork */}
      <label className="flex items-center justify-between gap-2 p-2.5 rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-card)] cursor-pointer text-xs">
        <div>
          <div className="font-medium">Sembunyikan Badan Mannequin</div>
          <div className="text-[10px] text-[var(--text-secondary)]">
            Aktifkan saat gambar karakter buatan LLM sudah ditempel ke tulang/pointer
          </div>
        </div>
        <input
          type="checkbox"
          aria-label="Sembunyikan Badan Mannequin"
          checked={Boolean(primaryActor.hide_mannequin_body)}
          onChange={(e) => onToggleHideBody(e.target.checked)}
          className="accent-[#cf6613] w-4 h-4 cursor-pointer"
        />
      </label>

      {/* + Tambah Pointer */}
      <form
        onSubmit={handlePointerSubmit}
        className="flex flex-col gap-2 p-2.5 rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-card)]"
      >
        <div className="text-xs font-semibold flex items-center gap-1.5">
          <Plus className="w-3.5 h-3.5 text-[#a855f7]" />
          <span>Tambah Pointer Kustom</span>
        </div>
        <div className="flex gap-1.5">
          <input
            type="text"
            aria-label="Nama Pointer Baru"
            placeholder="mis. topi, mikrofon, logo_dada"
            value={newPtrId}
            onChange={(e) => setNewPtrId(e.target.value)}
            className="flex-1 h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-panel)] text-xs"
          />
          <select
            aria-label="Tulang Induk Pointer"
            value={newPtrBone}
            onChange={(e) => setNewPtrBone(e.target.value)}
            className="h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-panel)] text-xs"
          >
            {MANNEQUIN_BONE_OPTIONS.map((b) => (
              <option key={b.id} value={b.id}>
                {b.label}
              </option>
            ))}
          </select>
          <button
            type="submit"
            aria-label="Tambah Pointer"
            className="h-7 px-2.5 rounded-[var(--radius-control)] bg-[#cf6613] text-white text-xs font-medium cursor-pointer shrink-0"
          >
            + Pointer
          </button>
        </div>
        {(primaryActor.pointers ?? []).length > 0 && (
          <div className="flex flex-col gap-1 pt-1">
            {(primaryActor.pointers ?? []).map((p) => (
              <div
                key={p.id}
                className="flex items-center justify-between text-[11px] px-2 py-1 rounded-[var(--radius-control)] bg-[var(--bg-panel)] border border-[var(--border-color)]"
              >
                <span>
                  <strong className="text-[#a855f7]">{p.id}</strong> · {p.bone}
                </span>
                <button
                  type="button"
                  aria-label={`Hapus pointer ${p.id}`}
                  onClick={() => onRemovePointer(p.id)}
                  className="text-[var(--text-dim)] hover:text-red-400 cursor-pointer"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                </button>
              </div>
            ))}
          </div>
        )}
      </form>

      {/* + Tempel Gambar Desain Karakter (LLM / User) */}
      <form
        onSubmit={handleAttachmentSubmit}
        className="flex flex-col gap-2 p-2.5 rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-card)]"
      >
        <div className="text-xs font-semibold flex items-center gap-1.5">
          <ImagePlus className="w-3.5 h-3.5 text-[#cf6613]" />
          <span>Tempel Gambar Karakter / Prop ke Tulang</span>
        </div>
        <div className="grid grid-cols-3 gap-1.5">
          <select
            aria-label="Target Tulang atau Pointer"
            value={attTarget}
            onChange={(e) => setAttTarget(e.target.value)}
            className="col-span-2 h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-panel)] text-xs"
          >
            {targetChoices.map((c) => (
              <option key={c.id} value={c.id}>
                {c.label}
              </option>
            ))}
          </select>
          <input
            type="number"
            step="0.05"
            min="0.1"
            max="3.0"
            aria-label="Ukuran Gambar Meter"
            value={attSize}
            onChange={(e) => setAttSize(e.target.value)}
            title="Ukuran (meter)"
            className="h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-panel)] text-xs font-mono"
          />
        </div>
        <div className="flex gap-1.5">
          <input
            type="text"
            aria-label="Path Gambar Relatif Workspace"
            placeholder="img/karakter_kepala.png"
            value={attImage}
            onChange={(e) => setAttImage(e.target.value)}
            className="flex-1 h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-panel)] text-xs font-mono"
          />
          <button
            type="submit"
            aria-label="Tempel Gambar"
            className="h-7 px-2.5 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-panel)] hover:bg-[var(--bg-hover)] text-xs font-medium cursor-pointer shrink-0"
          >
            Tempel
          </button>
        </div>
        {skinChain && (
          <label className="flex items-center gap-2 text-[11px] text-[var(--text-secondary)] cursor-pointer">
            <input
              type="checkbox"
              checked={attFlexSkin}
              onChange={(e) => setAttFlexSkin(e.target.checked)}
              className="w-3.5 h-3.5 accent-[#cf6613] cursor-pointer"
            />
            <span>
              Lentur Ikut Sendi 2.5D LBS ({skinChain.join(" → ")})
            </span>
          </label>
        )}
        {(primaryActor.attachments ?? []).length > 0 && (
          <div className="flex flex-col gap-1 pt-1">
            {(primaryActor.attachments ?? []).map((att) => (
              <div
                key={att.id}
                className="flex items-center justify-between text-[11px] px-2 py-1 rounded-[var(--radius-control)] bg-[var(--bg-panel)] border border-[var(--border-color)]"
              >
                <span className="truncate">
                  <strong>{att.target}</strong> ← <code className="font-mono">{att.image}</code>
                </span>
                <button
                  type="button"
                  aria-label={`Hapus tempelan ${att.id}`}
                  onClick={() => onRemoveAttachment(att.id)}
                  className="text-[var(--text-dim)] hover:text-red-400 cursor-pointer ml-1"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                </button>
              </div>
            ))}
          </div>
        )}
      </form>

      {errorMsg && (
        <div
          role="alert"
          className="p-2 rounded-[var(--radius-control)] border border-red-500/40 bg-red-500/10 text-xs text-red-400"
        >
          {errorMsg}
        </div>
      )}
      {statusMsg && (
        <div
          data-testid="mannequin-status-msg"
          className="p-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[11px] text-[var(--text-secondary)]"
        >
          {statusMsg}
        </div>
      )}
    </div>
  );
};

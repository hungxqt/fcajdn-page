import { useEffect, type ReactNode } from 'react';
import { X } from 'lucide-react';

export function Modal({
  open,
  title,
  onClose,
  children,
  footer,
}: {
  open: boolean;
  title: string;
  onClose: () => void;
  children: ReactNode;
  footer?: ReactNode;
}) {
  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        onClose();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [open, onClose]);

  if (!open) return null;

  return (
    <div
      className="modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-labelledby="modal-title"
      onClick={(e) => {
        if (e.target === e.currentTarget) {
          onClose();
        }
      }}
    >
      <div className="modal-panel">
        <div className="flex items-center justify-between gap-3">
          <h2 id="modal-title" className="section-title" style={{ margin: 0 }}>
            {title}
          </h2>
          <button
            type="button"
            className="btn btn-secondary btn-sm"
            aria-label="Đóng hộp thoại"
            onClick={onClose}
          >
            <X size={16} />
          </button>
        </div>
        <div className="mt-4">{children}</div>
        {footer ? (
          <div className="mt-6 flex items-center justify-end gap-2 flex-wrap">{footer}</div>
        ) : null}
      </div>
    </div>
  );
}

import type { ReactNode } from 'react';
import { Alert } from '@/components/ui/Alert';
import { Button } from '@/components/ui/Button';
import { Modal } from '@/components/ui/Modal';

export interface OutboxConfirmDialogProps {
  open: boolean;
  action: string;
  recipientCount: number | string;
  activeFilter: string;
  recipients?: string[];
  preview: ReactNode;
  children?: ReactNode;
  error?: string | null;
  busy?: boolean;
  finalLabel: string;
  confirmForm?: string;
  onClose: () => void;
  onConfirm?: () => void;
}

export function OutboxConfirmDialog({ open, action, recipientCount, activeFilter, recipients = [], preview, children, error, busy, finalLabel, confirmForm, onClose, onConfirm }: OutboxConfirmDialogProps) {
  return (
    <Modal
      open={open}
      title={`Xác nhận ${action}`}
      onClose={onClose}
      footer={<><Button variant="outline" disabled={busy} onClick={onClose}>Hủy</Button><Button type={confirmForm ? 'submit' : 'button'} form={confirmForm} loading={busy} onClick={onConfirm}>{finalLabel}</Button></>}
    >
      <div className="ui-flex ui-flex-col ui-gap-4" data-slot="outbox-confirm-dialog">
        {error ? <Alert tone="destructive">{error}</Alert> : null}
        <dl className="ui-m-0 grid grid-cols-1 gap-3 rounded-md bg-surface-muted p-4 sm:grid-cols-2">
          <div><dt className="text-xs font-medium uppercase tracking-wide text-text-muted">Người nhận</dt><dd className="ui-m-0 ui-mt-2 font-mono text-sm tabular-nums">{recipientCount}</dd></div>
          <div><dt className="text-xs font-medium uppercase tracking-wide text-text-muted">Bộ lọc đang dùng</dt><dd className="ui-m-0 ui-mt-2 text-sm text-text-default">{activeFilter}</dd></div>
        </dl>
        {recipients.length ? <div><strong className="text-sm text-text-strong">Hồ sơ bị ảnh hưởng</strong><ul className="mb-0 mt-2 max-h-32 overflow-y-auto pl-6 text-sm text-text-muted">{recipients.slice(0, 10).map((name) => <li key={name}>{name}</li>)}</ul></div> : null}
        <section className="rounded-md border border-solid border-border-hairline bg-surface-base p-4" aria-label="Bản xem trước mẫu">
          <span className="inline-flex rounded-lg border border-solid border-border-default bg-surface-muted px-3 py-1 text-xs font-medium text-text-default" data-slot="preview-label">Chế độ xem trước</span>
          <div className="ui-mt-3 text-sm text-text-default">{preview}</div>
        </section>
        {children}
      </div>
    </Modal>
  );
}

import { forwardRef } from 'react';
import { QRCodeSVG } from 'qrcode.react';
import { QR } from '../../lib/theme/palette.generated';

export const QRCodePanel = forwardRef<SVGSVGElement, { value: string; ticketId: string }>(
  function QRCodePanel({ value, ticketId }, ref) {
    return (
      <div className="theme-paper ui-flex size-ext-220 min-h-ext-220 min-w-ext-220 ui-items-center [justify-content:center] rounded-md bg-surface-base p-ext-16">
        <QRCodeSVG
          ref={ref}
          value={value}
          level="M"
          marginSize={4}
          bgColor={QR.background}
          fgColor={QR.foreground}
          role="img"
          aria-label={`Ticket QR code ${ticketId}`}
          className="block size-ext-188"
        />
      </div>
    );
  },
);

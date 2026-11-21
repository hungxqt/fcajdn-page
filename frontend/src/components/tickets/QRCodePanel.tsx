import { forwardRef, useState } from 'react';
import { QRCodeSVG } from 'qrcode.react';

export const QRCodePanel = forwardRef<SVGSVGElement, { value: string; ticketId: string }>(
  function QRCodePanel({ value, ticketId }, ref) {
    const [qrStyle] = useState(() => {
      const styles = getComputedStyle(document.documentElement);
      return {
        background: styles.getPropertyValue('--color-surface-base').trim(),
        foreground: styles.getPropertyValue('--color-surface-inverse').trim(),
      };
    });

    return (
      <div className="ui-flex size-ext-220 min-h-ext-220 min-w-ext-220 ui-items-center [justify-content:center] rounded-md bg-surface-base p-ext-16">
        {qrStyle ? (
          <QRCodeSVG
            ref={ref}
            value={value}
            level="M"
            marginSize={4}
            bgColor={qrStyle.background}
            fgColor={qrStyle.foreground}
            role="img"
            aria-label={`Ticket QR code ${ticketId}`}
            className="block size-ext-188"
          />
        ) : null}
      </div>
    );
  },
);

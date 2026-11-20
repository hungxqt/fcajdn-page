import { forwardRef } from 'react';
import { QRCodeSVG } from 'qrcode.react';

export const QRCodePanel = forwardRef<SVGSVGElement, { value: string; ticketId: string }>(
  function QRCodePanel({ value, ticketId }, ref) {
    return (
      <div className="ui-flex size-[220px] min-h-[220px] min-w-[220px] ui-items-center [justify-content:center] rounded-md border border-solid border-border-default bg-surface-base p-ext-16 shadow-ring">
        <QRCodeSVG
          ref={ref}
          value={value}
          size={188}
          level="M"
          marginSize={4}
          bgColor="#ffffff"
          fgColor="#000000"
          role="img"
          aria-label={`Mã QR vé ${ticketId}`}
          className="block size-[188px]"
        />
      </div>
    );
  },
);

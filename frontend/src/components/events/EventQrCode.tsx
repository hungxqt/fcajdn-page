import { QRCodeSVG } from 'qrcode.react';
import type { Ref } from 'react';
import type { eventQrLink } from '../../lib/eventQr';

export function EventQrCode({
  link,
  size,
  ref,
}: {
  link: ReturnType<typeof eventQrLink>;
  size: number;
  ref?: Ref<SVGSVGElement>;
}) {
  return (
    <QRCodeSVG
      ref={ref}
      value={link.url}
      size={size}
      level="M"
      marginSize={4}
      className="block h-auto max-w-full"
      role="img"
      aria-label={link.label}
    />
  );
}

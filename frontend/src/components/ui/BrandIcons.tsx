type BrandIconProps = { className?: string };

/** Decorative full-colour brand marks; always pair them with visible text, they carry no accessible name. */
export function FacebookIcon({ className = 'size-6' }: BrandIconProps) {
  return (
    <svg viewBox="0 0 24 24" className={`shrink-0 ${className}`} aria-hidden="true" focusable="false">
      <circle cx="12" cy="12" r="12" fill="#1877F2" />
      <path
        fill="#FFFFFF"
        d="M16.7 15.5l.55-3.5h-3.35V9.75c0-.96.47-1.89 1.97-1.89h1.52V4.88s-1.38-.24-2.7-.24c-2.76 0-4.56 1.67-4.56 4.7V12H7.07v3.5h3.06V24h3.77v-8.5h2.8z"
      />
    </svg>
  );
}

export function LinkedInIcon({ className = 'size-6' }: BrandIconProps) {
  return (
    <svg viewBox="0 0 24 24" className={`shrink-0 ${className}`} aria-hidden="true" focusable="false">
      <path
        fill="#0A66C2"
        d="M6.94 5a2 2 0 1 1-4-.002 2 2 0 0 1 4 .002ZM7 8.48H3V21h4V8.48Zm6.32 0H9.34V21h3.94v-6.57c0-3.66 4.77-4 4.77 0V21H22v-7.93c0-6.17-7.06-5.94-8.72-2.91l.04-1.68Z"
      />
    </svg>
  );
}

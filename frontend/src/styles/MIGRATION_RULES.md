# Tailwind migration rules

Apply these rules until legacy `global.css` utilities are removed.

1. **Check class collisions.** Unlayered legacy classes override Tailwind classes with the same name, including `gap-*`, `text-sm`, `flex`, `font-medium`, `mt-*`, and `table`. In shadcn components, use explicit token-backed classes and verify computed styles in a browser, not only class strings.
2. **Review every generated shadcn class.** FCAJ spacing is non-linear: steps 1–8 map to 6/8/10/12/14/20/24/40px. The root font size is 14px, so fractional and higher steps based on Tailwind's `0.25rem` spacing base resolve from 3.5px. Replace Nova assumptions such as `h-8`, `size-4`, fractional spacing, and unsupported radii with the intended FCAJ token utility.
3. **Reject off-token defaults.** Tailwind's default palette, shadows, radii, and type utilities remain available. New UI may use only FCAJ semantic tokens. Run `ui token-coverage`; when migration permits, reset unused default namespaces such as `--color-*` before defining project tokens.
4. **Do not extend the bridge.** New shadcn primitives use `data-slot`; new plain markup must avoid class names listed in the `legacy-bridge` layer. Delete that layer together with legacy utilities in Phase 7.

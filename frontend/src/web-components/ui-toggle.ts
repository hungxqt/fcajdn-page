/**
 * <ui-toggle> accessible custom element switch.
 * Uses ElementInternals (`role="switch"`, `ariaChecked`, custom `:state(checked)`),
 * sets `tabIndex = 0` in `connectedCallback`, and works cleanly under CSP `style-src 'self'`.
 */
export class UiToggleElement extends HTMLElement {
  static observedAttributes = ['checked', 'disabled', 'label'];

  #internals: ElementInternals | null = null;
  #onClick = () => this.toggle();
  #onKeyDown = (event: KeyboardEvent) => {
    if (event.key === ' ' || event.key === 'Enter') {
      event.preventDefault();
      this.toggle();
    }
  };

  constructor() {
    super();
    if (typeof this.attachInternals === 'function') {
      try {
        this.#internals = this.attachInternals();
        this.#internals.role = 'switch';
      } catch {
        this.#internals = null;
      }
    }
    if (!this.shadowRoot) {
      const root = this.attachShadow({ mode: 'open' });
      const track = document.createElement('span');
      track.setAttribute('part', 'track');
      track.setAttribute('aria-hidden', 'true');
      const thumb = document.createElement('span');
      thumb.setAttribute('part', 'thumb');
      track.appendChild(thumb);
      const labelSlot = document.createElement('slot');
      root.appendChild(track);
      root.appendChild(labelSlot);
    }
  }

  get checked(): boolean {
    return this.hasAttribute('checked');
  }

  set checked(next: boolean) {
    this.toggleAttribute('checked', Boolean(next));
  }

  get disabled(): boolean {
    return this.hasAttribute('disabled');
  }

  set disabled(next: boolean) {
    this.toggleAttribute('disabled', Boolean(next));
  }

  connectedCallback(): void {
    if (!this.hasAttribute('tabindex')) {
      this.tabIndex = this.disabled ? -1 : 0;
    }
    if (!this.#internals && !this.hasAttribute('role')) {
      this.setAttribute('role', 'switch');
    }
    this.syncA11yState();
    this.addEventListener('click', this.#onClick);
    this.addEventListener('keydown', this.#onKeyDown);
  }

  disconnectedCallback(): void {
    this.removeEventListener('click', this.#onClick);
    this.removeEventListener('keydown', this.#onKeyDown);
  }

  attributeChangedCallback(_name: string, oldVal: string | null, newVal: string | null): void {
    if (oldVal !== newVal) {
      this.syncA11yState();
    }
  }

  toggle(): void {
    if (this.disabled) return;
    const next = !this.checked;
    this.checked = next;
    this.dispatchEvent(new CustomEvent('ui-toggle-change', { detail: { checked: next }, bubbles: true }));
    this.dispatchEvent(new Event('change', { bubbles: true }));
  }

  private syncA11yState(): void {
    const isChecked = this.checked;
    const isDisabled = this.disabled;
    if (this.#internals) {
      this.#internals.ariaChecked = String(isChecked);
      this.#internals.ariaDisabled = String(isDisabled);
      if (this.#internals.states) {
        if (isChecked) this.#internals.states.add('checked');
        else this.#internals.states.delete('checked');
        if (isDisabled) this.#internals.states.add('disabled');
        else this.#internals.states.delete('disabled');
      } else {
        this.setAttribute('aria-checked', String(isChecked));
      }
    } else {
      this.setAttribute('aria-checked', String(isChecked));
      this.setAttribute('aria-disabled', String(isDisabled));
    }
    if (isDisabled) {
      this.setAttribute('tabindex', '-1');
    } else if (this.getAttribute('tabindex') === '-1') {
      this.setAttribute('tabindex', '0');
    }
    const label = this.getAttribute('label');
    if (label && !this.hasAttribute('aria-label')) {
      this.setAttribute('aria-label', label);
    }
  }
}

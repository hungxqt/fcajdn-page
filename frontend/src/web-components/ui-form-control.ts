/**
 * <ui-form-control> accessible Light-DOM wrapper for structured field grouping (hint & error slots).
 * Keeps labels and inputs in the same Light DOM tree so `for`/`id` and `aria-describedby` work everywhere.
 */
export class UiFormControlElement extends HTMLElement {
  static observedAttributes = ['error', 'required'];

  #internals: ElementInternals | null = null;

  constructor() {
    super();
    if (typeof this.attachInternals === 'function') {
      try {
        this.#internals = this.attachInternals();
      } catch {
        this.#internals = null;
      }
    }
  }

  connectedCallback(): void {
    this.syncErrorState();
  }

  attributeChangedCallback(_name: string, oldVal: string | null, newVal: string | null): void {
    if (oldVal !== newVal) {
      this.syncErrorState();
    }
  }

  private syncErrorState(): void {
    const hasError = Boolean(this.getAttribute('error')?.trim());
    if (hasError) {
      this.dataset.invalid = 'true';
      this.#internals?.states.add('invalid');
    } else {
      delete this.dataset.invalid;
      this.#internals?.states.delete('invalid');
    }
  }
}

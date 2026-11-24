export class ApiError extends Error {
  status: number;
  code: string;
  description: string;
  errors?: Record<string, unknown>;
  requestId?: string | null;
  retryAfterSeconds?: number | null;

  constructor(params: {
    status: number;
    code: string;
    description: string;
    errors?: Record<string, unknown>;
    requestId?: string | null;
    retryAfterSeconds?: number | null;
  }) {
    super(params.description || params.code);
    this.name = 'ApiError';
    this.status = params.status;
    this.code = params.code;
    this.description = params.description;
    this.errors = params.errors;
    this.requestId = params.requestId;
    this.retryAfterSeconds = params.retryAfterSeconds;
  }
}

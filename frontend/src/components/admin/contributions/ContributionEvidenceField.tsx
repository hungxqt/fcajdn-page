import { useId, useRef, useState } from "react";
import { FileUp, Link2, X } from "lucide-react";
import {
  EVIDENCE_ACCEPTED_TYPES,
  uploadContributionEvidence,
  type ContributionEvidenceInput,
} from "../../../lib/contributionsApi";
import { Button } from "../../ui/Button";
import { Input } from "../../ui/Input";
import { Label } from "../../ui/Label";
import {
  EVIDENCE_MAX_ITEMS,
  evidenceFileProblem,
  evidenceUploadErrorMessage,
} from "./evidenceRules";

export interface EvidenceItem {
  input: ContributionEvidenceInput;
  label: string;
}

/**
 * Evidence of a write dialog: up to three uploaded files or public HTTPS links. Files are checked
 * for type and size before the upload, and any 413 reads "The file exceeds the 10 MiB limit."
 */
export function ContributionEvidenceField({
  value,
  onChange,
  disabled,
}: {
  value: EvidenceItem[];
  onChange: (next: EvidenceItem[]) => void;
  disabled?: boolean;
}) {
  const baseId = useId();
  const fileId = `${baseId}-file`;
  const urlId = `${baseId}-url`;
  const errorId = `${baseId}-error`;
  const fileRef = useRef<HTMLInputElement>(null);
  const [url, setUrl] = useState("");
  const [uploading, setUploading] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const full = value.length >= EVIDENCE_MAX_ITEMS;

  const handleFile = async (file: File | undefined) => {
    if (!file) return;
    setProblem(null);
    const local = evidenceFileProblem(file);
    if (local) {
      setProblem(local);
      if (fileRef.current) fileRef.current.value = "";
      return;
    }
    setUploading(true);
    try {
      const uploaded = await uploadContributionEvidence(file);
      onChange([
        ...value,
        {
          input: { evidence_id: uploaded.id },
          label: uploaded.original_filename ?? file.name,
        },
      ]);
    } catch (err) {
      setProblem(evidenceUploadErrorMessage(err));
    } finally {
      setUploading(false);
      if (fileRef.current) fileRef.current.value = "";
    }
  };

  const addUrl = () => {
    const trimmed = url.trim();
    if (!trimmed) return;
    if (!/^https:\/\//i.test(trimmed)) {
      setProblem("Links must start with https://.");
      return;
    }
    setProblem(null);
    onChange([...value, { input: { url: trimmed }, label: trimmed }]);
    setUrl("");
  };

  return (
    <fieldset className="ui-m-0 ui-flex-col gap-2 border-0 p-0" aria-describedby={problem ? errorId : undefined}>
      <legend className="mb-1 text-sm font-medium text-text-strong">
        Evidence (optional, up to {EVIDENCE_MAX_ITEMS})
      </legend>
      {value.length > 0 ? (
        <ul className="ui-m-0 list-none space-y-1 p-0 text-sm">
          {value.map((item, index) => (
            <li key={`${item.label}-${index}`} className="ui-flex ui-items-center gap-2">
              <span className="min-w-0 flex-1 truncate text-text-strong" title={item.label}>
                {item.label}
              </span>
              <Button
                type="button"
                size="sm"
                variant="outline"
                aria-label={`Remove evidence ${item.label}`}
                disabled={disabled}
                onClick={() => onChange(value.filter((_, i) => i !== index))}
              >
                <X className="size-ext-14" aria-hidden="true" />
              </Button>
            </li>
          ))}
        </ul>
      ) : null}
      <div className="grid gap-2 sm:grid-cols-2">
        <div className="ui-flex-col gap-1">
          <Label htmlFor={fileId}>
            <FileUp className="size-ext-14" aria-hidden="true" /> Upload a file
          </Label>
          <input
            ref={fileRef}
            id={fileId}
            type="file"
            accept={EVIDENCE_ACCEPTED_TYPES.join(",")}
            disabled={disabled || uploading || full}
            aria-describedby={`${fileId}-hint`}
            className="text-sm text-text-muted"
            onChange={(e) => void handleFile(e.currentTarget.files?.[0])}
          />
          <span id={`${fileId}-hint`} className="text-xs text-text-subtle">
            PDF, PNG, JPEG or WebP, at most 10 MiB.
          </span>
        </div>
        <div className="ui-flex-col gap-1">
          <Label htmlFor={urlId}>
            <Link2 className="size-ext-14" aria-hidden="true" /> Or add a link
          </Label>
          <div className="ui-flex gap-2">
            <Input
              id={urlId}
              type="url"
              inputMode="url"
              placeholder="https://"
              value={url}
              disabled={disabled || full}
              onChange={(e) => setUrl(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  addUrl();
                }
              }}
            />
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={disabled || full || !url.trim()}
              onClick={addUrl}
            >
              Add
            </Button>
          </div>
        </div>
      </div>
      {uploading ? (
        <span className="text-xs text-text-muted" role="status">
          Uploading evidence...
        </span>
      ) : null}
      {problem ? (
        <span id={errorId} role="alert" className="text-xs font-medium text-status-error-text">
          {problem}
        </span>
      ) : null}
    </fieldset>
  );
}

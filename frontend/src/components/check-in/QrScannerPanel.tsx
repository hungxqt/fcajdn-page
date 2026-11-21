import { useCallback, useEffect, useRef, useState } from 'react';
import type QrScannerType from 'qr-scanner';
import { AlertCircle, Camera, CameraOff, Keyboard, ScanLine } from 'lucide-react';
import { Button } from '../ui/Button';
import { useOptionalAuth } from '../../context/AuthContext';
import { isValidTicketQrPayload } from '../../lib/tickets';

type ScannerPhase = 'idle' | 'requesting' | 'scanning' | 'accepted';

const destroyedInstances = new WeakSet<object>();

function stopVideoElementTracks(videoEl: HTMLVideoElement | null): void {
  if (!videoEl) return;
  const stream = videoEl.srcObject as { getTracks?: () => { stop: () => void }[] } | null;
  if (stream && typeof stream.getTracks === 'function') {
    for (const track of stream.getTracks()) {
      try {
        track.stop();
      } catch {
        // ignore track stop errors during teardown
      }
    }
  }
  try {
    videoEl.srcObject = null;
  } catch {
    // ignore read-only stub in test environments
  }
}

function safeDestroyScanner(scanner: QrScannerType | null | undefined): void {
  if (!scanner || destroyedInstances.has(scanner)) {
    return;
  }
  destroyedInstances.add(scanner);
  try {
    scanner.destroy();
  } catch {
    // ignore teardown errors
  }
}

function classifyCameraError(err: unknown): string {
  const errObj = typeof err === 'object' && err !== null ? (err as Record<string, unknown>) : null;
  const name = typeof errObj?.name === 'string' ? errObj.name : '';
  const msg =
    typeof err === 'string'
      ? err
      : typeof errObj?.message === 'string'
        ? errObj.message
        : '';
  const combined = `${name} ${msg}`.toLowerCase();

  if (
    name === 'NotAllowedError' ||
    name === 'PermissionDeniedError' ||
    name === 'SecurityError' ||
    combined.includes('permission') ||
    combined.includes('denied') ||
    combined.includes('not allowed')
  ) {
    return 'Cần quyền camera để quét QR. Bạn có thể nhập mã vé thủ công.';
  }

  if (
    name === 'NotFoundError' ||
    name === 'DevicesNotFoundError' ||
    name === 'OverconstrainedError' ||
    combined.includes('camera not found') ||
    combined.includes('device not found') ||
    combined.includes('no camera')
  ) {
    return 'Không tìm thấy camera khả dụng trên thiết bị này. Vui lòng sử dụng mục nhập mã vé thủ công bên dưới.';
  }

  return 'Không thể khởi tạo camera hoặc bộ giải mã QR. Vui lòng thử lại hoặc nhập mã vé thủ công bên dưới.';
}

export function QrScannerPanel({
  enabled,
  continuous = false,
  restartToken,
  onDecoded,
  onManualRequest,
}: {
  enabled: boolean;
  continuous?: boolean;
  restartToken?: number;
  onDecoded: (payload: string) => boolean | void | Promise<boolean | void>;
  onManualRequest?: () => void;
}) {
  const optionalAuth = useOptionalAuth();
  const hasAuthContext = optionalAuth !== null;
  const authUserId = optionalAuth?.user?.id ?? null;

  const [phase, setPhase] = useState<ScannerPhase>('idle');
  const [cameraError, setCameraError] = useState<string | null>(null);
  const [scanFeedbackError, setScanFeedbackError] = useState<string | null>(null);
  const [pausedByBackground, setPausedByBackground] = useState(false);

  const videoRef = useRef<HTMLVideoElement | null>(null);
  const scannerRef = useRef<QrScannerType | null>(null);
  const generationRef = useRef(0);
  const disposedRef = useRef(false);
  const acceptedLockRef = useRef(false);
  const lastContinuousPayloadRef = useRef<{ payload: string; acceptedAt: number } | null>(null);
  const stopControlRef = useRef<HTMLButtonElement | null>(null);
  const startControlRef = useRef<HTMLButtonElement | null>(null);
  const focusAfterRestartRef = useRef(false);
  const enabledRef = useRef(enabled);
  const continuousRef = useRef(continuous);
  const onDecodedRef = useRef(onDecoded);
  const onManualRequestRef = useRef(onManualRequest);
  const startCameraRef = useRef<() => Promise<void>>(async () => undefined);
  const previousRestartTokenRef = useRef(restartToken);
  const previousContinuousRef = useRef(continuous);
  const prevAuthUserIdRef = useRef<string | null>(authUserId);

  useEffect(() => {
    enabledRef.current = enabled;
    continuousRef.current = continuous;
    onDecodedRef.current = onDecoded;
    onManualRequestRef.current = onManualRequest;
  }, [continuous, enabled, onDecoded, onManualRequest]);

  const disposeActiveScanner = useCallback(() => {
    generationRef.current += 1;
    acceptedLockRef.current = false;
    const active = scannerRef.current;
    scannerRef.current = null;
    stopVideoElementTracks(videoRef.current);
    safeDestroyScanner(active);
  }, []);

  const stopAndResetToIdle = useCallback(
    (fromBackground = false) => {
      disposeActiveScanner();
      setScanFeedbackError(null);
      setPausedByBackground(fromBackground);
      setPhase('idle');
    },
    [disposeActiveScanner],
  );

  const startCamera = useCallback(async () => {
    if (!enabledRef.current || disposedRef.current) {
      return;
    }

    disposeActiveScanner();
    const myGen = ++generationRef.current;
    acceptedLockRef.current = false;
    setCameraError(null);
    setScanFeedbackError(null);
    setPausedByBackground(false);

    if (window.isSecureContext === false) {
      setPhase('idle');
      setCameraError(
        'Trình duyệt yêu cầu kết nối bảo mật HTTPS để sử dụng camera. Vui lòng nhập mã vé thủ công bên dưới.',
      );
      return;
    }

    if (!navigator.mediaDevices || typeof navigator.mediaDevices.getUserMedia !== 'function') {
      setPhase('idle');
      setCameraError(
        'Thiết bị hoặc trình duyệt này không hỗ trợ camera. Vui lòng nhập mã vé thủ công bên dưới.',
      );
      return;
    }

    const videoEl = videoRef.current;
    if (!videoEl) {
      return;
    }

    setPhase('requesting');

    try {
      // Guard before await #1
      if (disposedRef.current || !enabledRef.current || myGen !== generationRef.current) {
        return;
      }

      const permissionStream = await navigator.mediaDevices.getUserMedia({
        audio: false,
        video: { facingMode: { ideal: 'environment' } },
      });
      for (const track of permissionStream.getTracks()) track.stop();

      // Guard after the permission probe and before loading the decoder.
      if (disposedRef.current || !enabledRef.current || myGen !== generationRef.current) {
        return;
      }

      const { default: QrScanner } = await import('qr-scanner');

      // Guard after await #1 & before await #2
      if (disposedRef.current || !enabledRef.current || myGen !== generationRef.current) {
        return;
      }

      const scanner = new QrScanner(
        videoEl,
        (result) => {
          if (
            disposedRef.current ||
            !enabledRef.current ||
            myGen !== generationRef.current ||
            acceptedLockRef.current
          ) {
            return;
          }
          const rawPayload = typeof result?.data === 'string' ? result.data : '';
          if (!isValidTicketQrPayload(rawPayload)) {
            setScanFeedbackError('Mã QR không hợp lệ');
            return;
          }
          const previous = lastContinuousPayloadRef.current;
          if (
            continuousRef.current &&
            previous?.payload === rawPayload &&
            Date.now() - previous.acceptedAt < 2500
          ) {
            return;
          }
          lastContinuousPayloadRef.current = { payload: rawPayload, acceptedAt: Date.now() };

          acceptedLockRef.current = true;
          setScanFeedbackError(null);
          scanner.stop();
          stopVideoElementTracks(videoEl);
          setPhase('accepted');
          void Promise.resolve(onDecodedRef.current(rawPayload)).then((confirmed) => {
            if (
              confirmed === true &&
              continuousRef.current &&
              enabledRef.current &&
              !disposedRef.current &&
              myGen === generationRef.current
            ) {
              void startCameraRef.current();
            }
          });
        },
        {
          preferredCamera: 'environment',
          returnDetailedScanResult: true,
          maxScansPerSecond: 5,
          onDecodeError: () => undefined,
        },
      );

      scannerRef.current = scanner;

      await scanner.start();

      // Guard after await #2
      if (disposedRef.current || !enabledRef.current || myGen !== generationRef.current) {
        if (scannerRef.current === scanner) {
          scannerRef.current = null;
        }
        stopVideoElementTracks(videoEl);
        safeDestroyScanner(scanner);
        return;
      }

      setPhase('scanning');
      focusAfterRestartRef.current = false;
      window.setTimeout(() => stopControlRef.current?.focus(), 0);
    } catch (err) {
      const partial = scannerRef.current;
      if (partial) {
        scannerRef.current = null;
      }
      stopVideoElementTracks(videoEl);
      safeDestroyScanner(partial);

      if (disposedRef.current || !enabledRef.current || myGen !== generationRef.current) {
        return;
      }
      setPhase('idle');
      setCameraError(classifyCameraError(err));
      focusAfterRestartRef.current = false;
      window.setTimeout(() => startControlRef.current?.focus(), 0);
    }
  }, [disposeActiveScanner]);
  useEffect(() => {
    startCameraRef.current = startCamera;
  }, [startCamera]);

  useEffect(() => {
    if (restartToken === undefined || restartToken === previousRestartTokenRef.current) return;
    previousRestartTokenRef.current = restartToken;
    focusAfterRestartRef.current = true;
    void startCamera();
  }, [restartToken, startCamera]);

  useEffect(() => {
    const modeChanged = continuous !== previousContinuousRef.current;
    previousContinuousRef.current = continuous;
    if (!modeChanged || phase !== 'accepted') return;
    focusAfterRestartRef.current = true;
    void startCamera();
  }, [continuous, phase, startCamera]);

  useEffect(() => {
    if (phase === 'requesting') {
      window.setTimeout(() => stopControlRef.current?.focus(), 0);
    }
  }, [phase]);

  // Mount / unmount lifecycle guard
  useEffect(() => {
    disposedRef.current = false;
    return () => {
      disposedRef.current = true;
      disposeActiveScanner();
    };
  }, [disposeActiveScanner]);

  // Stop capture whenever `enabled` turns false
  useEffect(() => {
    if (!enabled) {
      disposeActiveScanner();
      Promise.resolve().then(() => {
        setScanFeedbackError(null);
        setPausedByBackground(false);
        setPhase('idle');
      });
    }
  }, [disposeActiveScanner, enabled]);

  // Stop capture immediately on logout / user switch when inside AuthProvider
  useEffect(() => {
    if (!hasAuthContext) return;
    if (prevAuthUserIdRef.current && prevAuthUserIdRef.current !== authUserId) {
      disposeActiveScanner();
      Promise.resolve().then(() => {
        setScanFeedbackError(null);
        setPausedByBackground(false);
        setPhase('idle');
      });
    }
    prevAuthUserIdRef.current = authUserId;
  }, [authUserId, disposeActiveScanner, hasAuthContext]);

  // Stop capture when document becomes hidden; require explicit user action to resume
  useEffect(() => {
    const handleVisibilityChange = () => {
      if (document.visibilityState === 'hidden' || document.hidden) {
        if (scannerRef.current !== null || phase !== 'idle') {
          stopAndResetToIdle(true);
        }
      }
    };

    document.addEventListener('visibilitychange', handleVisibilityChange);
    return () => {
      document.removeEventListener('visibilitychange', handleVisibilityChange);
    };
  }, [phase, stopAndResetToIdle]);

  const handleSwitchToManual = () => {
    stopAndResetToIdle(false);
    if (onManualRequestRef.current) {
      onManualRequestRef.current();
      return;
    }
    const manualInput = document.getElementById('manual-ticket-id');
    if (manualInput instanceof HTMLElement) {
      manualInput.focus();
    }
  };

  const effectivePhase: ScannerPhase =
    !enabled || (hasAuthContext && !authUserId) ? 'idle' : phase;
  const showViewport = effectivePhase === 'requesting' || effectivePhase === 'scanning';

  return (
    <div className="ui-flex ui-flex-col ui-gap-4">
      <p className="ui-m-0 ui-text-sm text-text-muted">
        Hình ảnh camera chỉ được giải mã mã QR ngay trên thiết bị của bạn, không tải lên máy chủ và
        không thu âm.
      </p>

      <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-3">
        {effectivePhase === 'idle' ? (
          <Button
            ref={startControlRef}
            aria-label="Quét QR bằng camera"
            variant="primary"
            className="min-h-control-lg"
            disabled={!enabled}
            onClick={() => void startCamera()}
          >
            <Camera size={18} aria-hidden="true" />
            <span>Quét QR</span>
          </Button>
        ) : null}

        {effectivePhase === 'requesting' || effectivePhase === 'scanning' ? (
          <>
            <Button
              ref={stopControlRef}
              variant="secondary"
              className="min-h-control-lg"
              onClick={() => stopAndResetToIdle(false)}
            >
              <CameraOff size={18} aria-hidden="true" />
              <span>Dừng camera</span>
            </Button>
            <Button variant="outline" className="min-h-control-lg" onClick={handleSwitchToManual}>
              <Keyboard size={18} aria-hidden="true" />
              <span>Chuyển sang nhập mã thủ công</span>
            </Button>
          </>
        ) : null}

        {effectivePhase === 'accepted' ? (
          <>
            {restartToken === undefined ? (
              <Button variant="primary" className="min-h-control-lg" disabled={!enabled} onClick={() => void startCamera()}>
                <ScanLine size={18} aria-hidden="true" />
                <span>Quét vé tiếp theo</span>
              </Button>
            ) : null}
            <Button variant="outline" className="min-h-control-lg" onClick={handleSwitchToManual}>
              <Keyboard size={18} aria-hidden="true" />
              <span>Chuyển sang nhập mã thủ công</span>
            </Button>
          </>
        ) : null}

        {effectivePhase === 'requesting' ? (
          <span className="ui-text-sm text-text-muted" role="status">
            Đang khởi động camera...
          </span>
        ) : effectivePhase === 'scanning' ? (
          <span className="ui-text-sm text-text-muted" role="status">
            Đang quét mã QR...
          </span>
        ) : effectivePhase === 'accepted' ? (
          <span className="ui-text-sm text-text-muted" role="status">
            Đã đọc mã QR — tạm dừng camera để đối chiếu kết quả.
          </span>
        ) : null}
      </div>

      {pausedByBackground && effectivePhase === 'idle' ? (
        <div className="ui-flex ui-gap-3 rounded-md border border-solid border-border-default bg-surface-muted p-4 ui-text-sm text-text-muted" role="status">
          <div className="min-w-0 ui-flex-1">
            Camera đã tạm dừng khi rời màn hình. Nhấn <strong>Quét QR</strong> để tiếp tục quét.
          </div>
        </div>
      ) : null}

      {cameraError ? (
        <div className="ui-flex ui-gap-3 rounded-md border border-solid border-status-error-ring bg-status-error-surface p-4 ui-text-sm text-status-error-text" role="alert">
          <AlertCircle size={18} className="mt-0-5 shrink-0" aria-hidden="true" />
          <div className="min-w-0 ui-flex-1">{cameraError}</div>
        </div>
      ) : null}

      {scanFeedbackError ? (
        <div className="ui-flex ui-gap-3 rounded-md border border-solid border-status-error-ring bg-status-error-surface p-4 ui-text-sm text-status-error-text" role="status">
          <AlertCircle size={18} className="mt-0-5 shrink-0" aria-hidden="true" />
          <div className="min-w-0 ui-flex-1">{scanFeedbackError}</div>
        </div>
      ) : null}

      <div className={showViewport ? 'relative mx-auto aspect-square w-full max-w-modal overflow-hidden rounded-md border border-solid border-border-focus bg-surface-inverse' : 'hidden'}>
        <video
          ref={videoRef}
          className="block size-full object-cover"
          playsInline
          muted
          aria-label="Khung hình camera quét mã QR"
        />
        {effectivePhase === 'scanning' ? <div className="pointer-events-none absolute inset-8 rounded-sm border-2 border-solid border-text-inverse" aria-hidden="true" /> : null}
      </div>
    </div>
  );
}

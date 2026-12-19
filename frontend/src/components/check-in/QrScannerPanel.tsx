import { useCallback, useEffect, useRef, useState } from 'react';
import type QrScannerType from 'qr-scanner';
import { AlertCircle, Camera, CameraOff, Flashlight, Keyboard, ScanLine } from 'lucide-react';
import { Button } from '../ui/Button';
import { useOptionalAuth } from '../../context/AuthContext';
import { isValidTicketQrPayload } from '../../lib/tickets';

type ScannerPhase = 'idle' | 'requesting' | 'scanning' | 'accepted' | 'accepted-live';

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
    return 'Camera permission is needed to scan QR codes. You can enter the ticket code manually.';
  }

  if (
    name === 'NotFoundError' ||
    name === 'DevicesNotFoundError' ||
    name === 'OverconstrainedError' ||
    combined.includes('camera not found') ||
    combined.includes('device not found') ||
    combined.includes('no camera')
  ) {
    return 'No camera is available on this device. Use manual ticket code entry below.';
  }

  return 'Could not start the camera or the QR decoder. Try again or enter the ticket code manually below.';
}

export function QrScannerPanel({
  enabled,
  continuous = false,
  restartToken,
  onDecoded,
  onInvalidCode,
  onCameraRequest,
  onManualRequest,
}: {
  enabled: boolean;
  continuous?: boolean;
  restartToken?: number;
  onDecoded: (payload: string) => 'busy' | boolean | void | Promise<boolean | void>;
  onInvalidCode?: () => void;
  onCameraRequest?: () => void;
  onManualRequest?: () => void;
}) {
  const optionalAuth = useOptionalAuth();
  const hasAuthContext = optionalAuth !== null;
  const authUserId = optionalAuth?.user?.id ?? null;

  const [phase, setPhase] = useState<ScannerPhase>('idle');
  const [cameraError, setCameraError] = useState<string | null>(null);
  const [scanFeedbackError, setScanFeedbackError] = useState<string | null>(null);
  const [pausedByBackground, setPausedByBackground] = useState(false);

  const [flashSupported, setFlashSupported] = useState(false);
  const [flashOn, setFlashOn] = useState(false);
  const [flashPending, setFlashPending] = useState(false);
  const [flashError, setFlashError] = useState(false);
  const retainedStreamRef = useRef(false);
  const lastInvalidPayloadRef = useRef<{ payload: string; decodedAt: number } | null>(null);

  const videoRef = useRef<HTMLVideoElement | null>(null);
  const scannerRef = useRef<QrScannerType | null>(null);
  const generationRef = useRef(0);
  const disposedRef = useRef(false);
  const acceptedLockRef = useRef(false);
  const lastContinuousPayloadRef = useRef<{ payload: string; acceptedAt: number } | null>(null);
  const stopControlRef = useRef<HTMLButtonElement | null>(null);
  const startControlRef = useRef<HTMLButtonElement | null>(null);
  const enabledRef = useRef(enabled);
  const continuousRef = useRef(continuous);
  const onDecodedRef = useRef(onDecoded);
  const onManualRequestRef = useRef(onManualRequest);
  const onInvalidCodeRef = useRef(onInvalidCode);
  const previousRestartTokenRef = useRef(restartToken);
  const previousContinuousRef = useRef(continuous);
  const prevAuthUserIdRef = useRef<string | null>(authUserId);

  useEffect(() => {
    enabledRef.current = enabled;
    continuousRef.current = continuous;
    onDecodedRef.current = onDecoded;
    onInvalidCodeRef.current = onInvalidCode;
    onManualRequestRef.current = onManualRequest;
  }, [continuous, enabled, onDecoded, onInvalidCode, onManualRequest]);

  const disposeActiveScanner = useCallback(() => {
    generationRef.current += 1;
    acceptedLockRef.current = false;
    retainedStreamRef.current = false;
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
    if (!enabledRef.current || disposedRef.current || document.visibilityState === 'hidden') {
      return;
    }

    disposeActiveScanner();
    const myGen = ++generationRef.current;
    acceptedLockRef.current = false;
    setCameraError(null);
    setFlashSupported(false);
    setFlashOn(false);
    setFlashPending(false);
    setFlashError(false);
    setScanFeedbackError(null);
    setPausedByBackground(false);

    if (window.isSecureContext === false) {
      setPhase('idle');
      setCameraError(
        'The browser requires a secure HTTPS connection to use the camera. Enter the ticket code manually below.',
      );
      return;
    }

    if (!navigator.mediaDevices || typeof navigator.mediaDevices.getUserMedia !== 'function') {
      setPhase('idle');
      setCameraError(
        'This device or browser does not support the camera. Enter the ticket code manually below.',
      );
      return;
    }

    const videoEl = videoRef.current;
    if (!videoEl) {
      return;
    }

    setPhase('requesting');

    try {
      const stream = await navigator.mediaDevices.getUserMedia({
        audio: false,
        video: { facingMode: { ideal: 'environment' } },
      });
      if (disposedRef.current || !enabledRef.current || myGen !== generationRef.current) {
        for (const track of stream.getTracks()) track.stop();
        return;
      }
      // qr-scanner starts decoding this stream directly when the video already owns it.
      videoEl.srcObject = stream;
      const { default: QrScanner } = await import('qr-scanner');
      if (disposedRef.current || !enabledRef.current || myGen !== generationRef.current) return;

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
            setScanFeedbackError('Invalid QR code');
            const previous = lastInvalidPayloadRef.current;
            if (continuousRef.current &&
                (previous?.payload !== rawPayload || Date.now() - previous.decodedAt >= 2500)) {
              lastInvalidPayloadRef.current = { payload: rawPayload, decodedAt: Date.now() };
              onInvalidCodeRef.current?.();
            }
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
          acceptedLockRef.current = true;
          const submission = onDecodedRef.current(rawPayload);
          if (submission === 'busy') {
            acceptedLockRef.current = false;
            return;
          }

          lastContinuousPayloadRef.current = { payload: rawPayload, acceptedAt: Date.now() };
          setScanFeedbackError(null);
          retainedStreamRef.current = continuousRef.current;
          if (!retainedStreamRef.current) {
            scanner.stop();
            stopVideoElementTracks(videoEl);
          }
          setPhase(retainedStreamRef.current ? 'accepted-live' : 'accepted');
          void Promise.resolve(submission).then((confirmed) => {
            if (confirmed === true && continuousRef.current && retainedStreamRef.current &&
                enabledRef.current && !disposedRef.current && myGen === generationRef.current) {
              acceptedLockRef.current = false;
              setPhase('scanning');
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

      if (disposedRef.current || !enabledRef.current || myGen !== generationRef.current) {
        if (scannerRef.current === scanner) disposeActiveScanner();
        safeDestroyScanner(scanner);
        return;
      }

      setPhase('scanning');
      window.setTimeout(() => stopControlRef.current?.focus(), 0);
      // hasFlash can open a temporary stream when no video stream is attached.
      if (videoEl.srcObject && typeof scanner.hasFlash === 'function') {
        void scanner.hasFlash().then((supported) => {
          if (scannerRef.current === scanner) setFlashSupported(supported);
        }).catch(() => undefined);
      }
    } catch (err) {
      if (disposedRef.current || !enabledRef.current || myGen !== generationRef.current) return;
      disposeActiveScanner();
      setPhase('idle');
      setCameraError(classifyCameraError(err));
      window.setTimeout(() => startControlRef.current?.focus(), 0);
    }
  }, [disposeActiveScanner]);
  const resumeOrStartCamera = useCallback(() => {
    if (retainedStreamRef.current && scannerRef.current) {
      acceptedLockRef.current = false;
      setPhase('scanning');
    } else {
      void startCamera();
    }
  }, [startCamera]);

  useEffect(() => {
    if (restartToken === undefined || restartToken === previousRestartTokenRef.current) return;
    previousRestartTokenRef.current = restartToken;
    if (!pausedByBackground) resumeOrStartCamera();
  }, [pausedByBackground, restartToken, resumeOrStartCamera]);

  useEffect(() => {
    const modeChanged = continuous !== previousContinuousRef.current;
    previousContinuousRef.current = continuous;
    if (!modeChanged || (phase !== 'accepted' && phase !== 'accepted-live')) return;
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

  const handleCameraRequest = () => {
    onCameraRequest?.();
    resumeOrStartCamera();
  };

  const handleToggleFlash = async () => {
    const scanner = scannerRef.current;
    if (!scanner || flashPending) return;
    setFlashPending(true);
    setFlashError(false);
    try {
      await scanner.toggleFlash();
      if (scannerRef.current === scanner) setFlashOn(scanner.isFlashOn());
    } catch {
      if (scannerRef.current === scanner) setFlashError(true);
    } finally {
      if (scannerRef.current === scanner) setFlashPending(false);
    }
  };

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
  const captureActive = effectivePhase === 'requesting' || effectivePhase === 'scanning' ||
    effectivePhase === 'accepted-live';
  const showResume = pausedByBackground && effectivePhase === 'idle';

  return (
    <div className="ui-flex ui-flex-col ui-gap-2 sm:ui-gap-4">
      <p className="ui-m-0 ui-text-sm text-text-muted max-sm:sr-only">
        Camera images are decoded for QR codes on your device only. They are not uploaded to the server and
        no audio is recorded.
      </p>

      <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
        {effectivePhase === 'idle' && !showResume ? (
          <Button
            ref={startControlRef}
            aria-label="Scan QR with camera"
            variant="primary"
            className="min-h-control-lg max-sm:px-2"
            disabled={!enabled}
            onClick={handleCameraRequest}
          >
            <Camera size={18} aria-hidden="true" />
            <span>Scan QR</span>
          </Button>
        ) : null}

        {captureActive ? (
          <>
            <Button
              ref={stopControlRef}
              variant="secondary"
              className="min-h-control-lg max-sm:px-2"
              onClick={() => stopAndResetToIdle(false)}
            >
              <CameraOff size={18} aria-hidden="true" />
              <span>Stop camera</span>
            </Button>
            <Button variant="outline" className="min-h-control-lg max-sm:px-2" aria-label="Switch to manual entry" onClick={handleSwitchToManual}>
              <Keyboard size={18} aria-hidden="true" />
              <span><span className="max-sm:sr-only">Switch to </span>Manual entry</span>
            </Button>
          </>
        ) : null}

        {effectivePhase === 'accepted' && !captureActive ? (
          <>
            {restartToken === undefined ? (
              <Button variant="primary" className="min-h-control-lg max-sm:px-2" disabled={!enabled} onClick={() => void startCamera()}>
                <ScanLine size={18} aria-hidden="true" />
                <span>Scan next ticket</span>
              </Button>
            ) : null}
            <Button variant="outline" className="min-h-control-lg max-sm:px-2" onClick={handleSwitchToManual}>
              <Keyboard size={18} aria-hidden="true" />
              <span>Switch to manual entry</span>
            </Button>
          </>
        ) : null}

        {effectivePhase === 'requesting' ? (
          <span className="ui-text-sm text-text-muted max-sm:sr-only" role="status">
            Starting camera...
          </span>
        ) : effectivePhase === 'scanning' ? (
          <span className="ui-text-sm text-text-muted max-sm:sr-only" role="status">
            Scanning for QR code...
          </span>
        ) : effectivePhase === 'accepted' || effectivePhase === 'accepted-live' ? (
          <span className="ui-text-sm text-text-muted max-sm:sr-only" role="status">
            {captureActive ? 'QR code read. Resolve the result to continue.' : 'QR code read. Camera paused so you can review the result.'}
          </span>
        ) : null}
      </div>

      {cameraError ? (
        <div className="ui-flex ui-gap-3 rounded-md border border-solid border-status-error-ring bg-status-error-surface p-4 ui-text-sm text-status-error-text" role="alert">
          <AlertCircle size={18} className="mt-0-5 shrink-0" aria-hidden="true" />
          <div className="min-w-0 ui-flex-1">{cameraError}</div>
        </div>
      ) : null}

      {flashError && captureActive ? <p className="ui-m-0 ui-text-sm text-status-error-text" role="status">Could not change the camera flash.</p> : null}

      {scanFeedbackError ? (
        <div className="ui-flex ui-gap-3 rounded-md border border-solid border-status-error-ring bg-status-error-surface p-4 ui-text-sm text-status-error-text" role="status">
          <AlertCircle size={18} className="mt-0-5 shrink-0" aria-hidden="true" />
          <div className="min-w-0 ui-flex-1">{scanFeedbackError}</div>
        </div>
      ) : null}

      <div className={(captureActive || showResume) ? 'theme-stage relative mx-auto aspect-video w-full max-w-modal overflow-hidden rounded-md border border-solid border-border-focus bg-surface-inverse sm:aspect-square' : 'theme-stage hidden'}>
        <video
          ref={videoRef}
          className={showResume ? 'hidden' : 'block size-full object-cover'}
          playsInline
          muted
          aria-label="Camera frame for scanning QR codes"
        />
        {showResume ? (
          <div className="absolute inset-0 ui-flex ui-items-center justify-center">
            <Button ref={startControlRef} size="lg" aria-label="Resume scanning (Scan QR)" onClick={handleCameraRequest}>
              <Camera size={18} aria-hidden="true" />
              Resume scanning
            </Button>
          </div>
        ) : null}
        {captureActive && effectivePhase !== 'requesting' && flashSupported ? (
          <Button
            className="absolute right-2 top-2 min-h-control-lg"
            variant="secondary"
            aria-pressed={flashOn}
            disabled={flashPending}
            onClick={() => void handleToggleFlash()}
          >
            <Flashlight size={18} aria-hidden="true" />
            Flash
          </Button>
        ) : null}
        {effectivePhase === 'scanning' ? <div className="pointer-events-none absolute inset-8 rounded-sm border-2 border-solid border-text-inverse" aria-hidden="true" /> : null}
      </div>
    </div>
  );
}

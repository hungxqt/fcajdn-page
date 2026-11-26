import { useCallback, useEffect, useRef } from 'react';

type Feedback = 'checked_in' | 'already_checked_in' | 'error';

const signals: Record<Feedback, { frequency: number; duration: number; vibration: number | number[] }> = {
  checked_in: { frequency: 880, duration: 0.08, vibration: 60 },
  already_checked_in: { frequency: 520, duration: 0.14, vibration: [45, 60, 45] },
  error: { frequency: 260, duration: 0.22, vibration: [110, 60, 110] },
};

export function useExpressFeedback(enabled: boolean) {
  const audioRef = useRef<AudioContext | null>(null);
  const enabledRef = useRef(enabled);
  useEffect(() => {
    enabledRef.current = enabled;
  }, [enabled]);

  useEffect(() => () => {
    const context = audioRef.current;
    audioRef.current = null;
    if (context) void context.close().catch(() => undefined);
  }, []);

  const primeAudio = useCallback(() => {
    if (!enabledRef.current || !window.AudioContext) return null;
    try {
      const context = audioRef.current ??= new AudioContext();
      if (context.state === 'suspended') void context.resume().catch(() => undefined);
      return context;
    } catch {
      return null;
    }
  }, []);

  const playFeedback = useCallback((kind: Feedback) => {
    if (!enabledRef.current) return;
    const { frequency, duration, vibration } = signals[kind];
    try {
      if (!window.matchMedia?.('(prefers-reduced-motion: reduce)').matches) {
        navigator.vibrate?.(vibration);
      }
    } catch {
      // Some browsers expose vibration but block it without user activation.
    }

    try {
      const context = primeAudio();
      if (!context) return;
      const oscillator = context.createOscillator();
      const gain = context.createGain();
      oscillator.frequency.setValueAtTime(frequency, context.currentTime);
      gain.gain.setValueAtTime(0.04, context.currentTime);
      oscillator.connect(gain);
      gain.connect(context.destination);
      oscillator.addEventListener('ended', () => {
        oscillator.disconnect();
        gain.disconnect();
      }, { once: true });
      oscillator.start();
      oscillator.stop(context.currentTime + duration);
    } catch {
      // Admission remains usable even when device audio is unavailable.
    }
  }, [primeAudio]);

  return { primeAudio, playFeedback };
}

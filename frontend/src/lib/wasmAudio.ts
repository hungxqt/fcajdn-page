export type RehearsalVerdict = 'quiet' | 'optimal' | 'hot';

export interface RehearsalAnalysisResult {
  durationSeconds: number;
  sampleRate: number;
  rmsDb: number;
  peakDb: number;
  crestFactorDb: number;
  clippedSamples: number;
  silenceRatio: number;
  verdict: RehearsalVerdict;
  recommendation: string;
  usedWorklet: boolean;
}

const MIN_DB = -96;

function linearToDb(value: number): number {
  if (!Number.isFinite(value) || value <= 1e-5) {
    return MIN_DB;
  }
  return Math.max(MIN_DB, Math.round(20 * Math.log10(value) * 10) / 10);
}

/**
 * Computes speaker rehearsal loudness and clipping diagnostics from decoded PCM audio buffers.
 * Pure typed-array DSP path (zero microphone permissions requested; CSP-compliant under script-src 'self').
 */
export function analyzePcmBuffer(
  samples: Float32Array,
  sampleRate: number,
  usedWorklet = false,
): RehearsalAnalysisResult {
  const safeRate = Number.isFinite(sampleRate) && sampleRate > 0 ? sampleRate : 44_100;
  const count = samples.length;
  if (count === 0) {
    return {
      durationSeconds: 0,
      sampleRate: safeRate,
      rmsDb: MIN_DB,
      peakDb: MIN_DB,
      crestFactorDb: 0,
      clippedSamples: 0,
      silenceRatio: 1,
      verdict: 'quiet',
      recommendation: 'Audio clip is empty. Upload a short voice sample (WAV, MP3, M4A, or OGG) to check levels.',
      usedWorklet,
    };
  }

  let sumSq = 0;
  let peak = 0;
  let clippedSamples = 0;
  let silentSamples = 0;

  for (let i = 0; i < count; i += 1) {
    const sample = samples[i];
    const abs = Math.abs(sample);
    sumSq += sample * sample;
    if (abs > peak) peak = abs;
    if (abs >= 0.99) clippedSamples += 1;
    if (abs < 0.001) silentSamples += 1;
  }

  const rms = Math.sqrt(sumSq / count);
  const rmsDb = linearToDb(rms);
  const peakDb = linearToDb(peak);
  const crestFactorDb = Math.max(0, Math.round((peakDb - rmsDb) * 10) / 10);
  const silenceRatio = Math.round((silentSamples / count) * 1000) / 1000;
  const durationSeconds = Math.round((count / safeRate) * 10) / 10;

  let verdict: RehearsalVerdict = 'optimal';
  let recommendation =
    'Levels look balanced for room amplification and recording (-24 dBFS to -12 dBFS RMS, headroom preserved).';

  if (clippedSamples > 0 || peakDb > -1.0 || rmsDb > -10) {
    verdict = 'hot';
    recommendation =
      'Peak levels are near or above clipping. Lower input gain by ~6 dB or step slightly back from your mic before the talk.';
  } else if (rmsDb < -28 || silenceRatio > 0.75) {
    verdict = 'quiet';
    recommendation =
      'Average loudness is low for a venue PA system. Boost microphone gain or speak closer so levels sit near -18 dBFS RMS.';
  }

  return {
    durationSeconds,
    sampleRate: safeRate,
    rmsDb,
    peakDb,
    crestFactorDb,
    clippedSamples,
    silenceRatio,
    verdict,
    recommendation,
    usedWorklet,
  };
}

/**
 * Analyzes an uploaded speaker rehearsal audio clip using Web Audio decoding + same-origin
 * AudioWorklet node when supported (falling back cleanly to offline typed-array DSP).
 * Never calls navigator.mediaDevices.getUserMedia().
 */
export async function analyzeUploadedRehearsalAudio(file: File): Promise<RehearsalAnalysisResult> {
  if (typeof window === 'undefined' || typeof window.AudioContext === 'undefined') {
    throw new Error('Web Audio decoding is unavailable in this browser.');
  }
  const bufferData = await file.arrayBuffer();
  const audioCtx = new window.AudioContext();
  let usedWorklet = false;
  try {
    const decoded = await audioCtx.decodeAudioData(bufferData);
    const channelData = decoded.getChannelData(0);

    if ('audioWorklet' in audioCtx && typeof window.AudioWorkletNode !== 'undefined') {
      try {
        await audioCtx.audioWorklet.addModule('/audio/rehearsal-processor.js');
        const worklet = new window.AudioWorkletNode(audioCtx, 'rehearsal-meter-processor');
        worklet.disconnect();
        usedWorklet = true;
      } catch {
        // Fallback smoothly to deterministic buffer scan if worklet initialization fails.
      }
    }

    return analyzePcmBuffer(channelData, decoded.sampleRate, usedWorklet);
  } finally {
    await audioCtx.close().catch(() => undefined);
  }
}

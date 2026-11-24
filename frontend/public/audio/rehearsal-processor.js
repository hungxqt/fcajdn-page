// AudioWorkletProcessor executed from same-origin ('self') for uploaded/buffer audio rehearsal analysis.
// Zero microphone capture (microphone=() in Permissions-Policy).
class RehearsalMeterProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.sumSquares = 0;
    this.peak = 0;
    this.clippedSamples = 0;
    this.silentSamples = 0;
    this.totalSamples = 0;
    this.sinceReport = 0;
  }

  process(inputs) {
    const input = inputs[0];
    if (!input || input.length === 0) {
      return true;
    }
    const channel = input[0];
    if (!channel || channel.length === 0) {
      return true;
    }

    for (let i = 0; i < channel.length; i += 1) {
      const sample = channel[i];
      const abs = Math.abs(sample);
      this.sumSquares += sample * sample;
      if (abs > this.peak) this.peak = abs;
      if (abs >= 0.99) this.clippedSamples += 1;
      if (abs < 0.001) this.silentSamples += 1;
      this.totalSamples += 1;
      this.sinceReport += 1;
    }

    if (this.sinceReport >= 4800 && this.totalSamples > 0) {
      const rms = Math.sqrt(this.sumSquares / this.totalSamples);
      this.port.postMessage({
        rms,
        peak: this.peak,
        clippedSamples: this.clippedSamples,
        silentRatio: this.silentSamples / this.totalSamples,
        totalSamples: this.totalSamples,
      });
      this.sinceReport = 0;
    }
    return true;
  }
}

registerProcessor('rehearsal-meter-processor', RehearsalMeterProcessor);

import { createSignal, Show, For } from 'solid-js';
import {
  showToast,
  trimVideoAttachment,
  captureVideoFrame,
  setActiveModal,
  activeModal
} from '../store';
import {
  formatBytes,
  GHOST_BTN,
  isHdVideo,
  PRIMARY_BTN,
  SD_VIDEO_SHORT_SIDE,
  toggleState
} from './shared';
import Segmented from '../Segmented';
import {
  Scissors,
  Play,
  Pause,
  Camera,
  Image as ImageIcon,
  Volume2,
  VolumeX,
  Check,
  RefreshCw,
  Film
} from '../../icons';

const PRESETS = [
  { label: '15s', sec: 15, hint: 'First 15 seconds' },
  { label: '30s', sec: 30, hint: 'First 30 seconds (Status length)' },
  { label: '60s', sec: 60, hint: 'First 60 seconds' }
];
/** Smallest selection the handles allow, in seconds. */
const MIN_SPAN = 0.5;

export default function VideoTrimmerModal(props: {
  data: {
    videoUrl: string;
    duration?: number;
    onTrim?: (blobUrl: string, b64: string, duration: number) => void;
    returnToDirectMessage?: boolean;
    returnToCreateCampaign?: boolean;
    campaignId?: number;
    fileName?: string;
  };
  onClose: () => void;
}) {
  const [videoRef, setVideoRef] = createSignal<HTMLVideoElement | null>(null);
  const [videoDuration, setVideoDuration] = createSignal(0);
  const [videoCurrentTime, setVideoCurrentTime] = createSignal(0);
  const [videoPlaying, setVideoPlaying] = createSignal(false);
  const [videoMuted, setVideoMuted] = createSignal(false);
  const [videoPreserveHd, setVideoPreserveHd] = createSignal(true);
  /** Whether the source is above standard quality at all; set when metadata loads. */
  const [canHd, setCanHd] = createSignal(false);
  const [startTime, setStartTime] = createSignal(0);
  const [endTime, setEndTime] = createSignal(30);
  const [filmstripFrames, setFilmstripFrames] = createSignal<string[]>([]);
  const [isTrimming, setIsTrimming] = createSignal(false);
  const [isCapturing, setIsCapturing] = createSignal(false);
  const filmstripCache: Record<string, string[]> = {};
  const formatFileSize = formatBytes;
  function formatTime(s: number) {
    const m = Math.floor(s / 60);
    const sec = Math.floor(s % 60);
    return `${m}:${sec < 10 ? '0' : ''}${sec}`;
  }

  const cutVideoData = () => props.data;
  const selectedDuration = () => Math.max(0, endTime() - startTime());
  const estSize = () => {
    const sel = selectedDuration();
    return Math.min(15 * 1024 * 1024, Math.round(sel * 220 * 1024));
  };

  const onVideoLoaded = (e: Event) => {
    const v = e.currentTarget as HTMLVideoElement;
    const dur = v.duration || 0;
    setVideoDuration(dur);
    setStartTime(0);
    setEndTime(dur);
    // A video cut without HD reopens without HD: the state comes from its resolution.
    const hd = isHdVideo(v.videoWidth, v.videoHeight);
    setCanHd(hd);
    setVideoPreserveHd(hd);
    generateFilmstrip(v, dur);
  };

  const generateFilmstrip = async (v: HTMLVideoElement, dur: number) => {
    if (!dur || isNaN(dur) || !v.src) return;
    if (filmstripCache[v.src]) {
      setFilmstripFrames(filmstripCache[v.src]);
      return;
    }
    try {
      const count = 7;
      const step = dur / count;
      const canvas = document.createElement('canvas');
      canvas.width = 80;
      canvas.height = 45;
      const ctx = canvas.getContext('2d');
      if (!ctx) return;

      const tempVideo = document.createElement('video');
      tempVideo.src = v.src;
      tempVideo.crossOrigin = 'anonymous';
      tempVideo.muted = true;
      await new Promise((r) => {
        tempVideo.onloadeddata = r;
        setTimeout(r, 2000);
      });

      const frames: string[] = [];
      for (let i = 0; i < count; i++) {
        const t = Math.min(dur, i * step + step / 2);
        tempVideo.currentTime = t;
        await new Promise((r) => {
          tempVideo.onseeked = r;
          setTimeout(r, 600);
        });
        ctx.drawImage(tempVideo, 0, 0, 80, 45);
        frames.push(canvas.toDataURL('image/jpeg', 0.6));
      }
      tempVideo.pause();
      tempVideo.removeAttribute('src');
      tempVideo.load();

      filmstripCache[v.src] = frames;
      setFilmstripFrames(frames);
    } catch {
      // Filmstrip optional fallback
    }
  };

  const togglePlay = () => {
    const v = videoRef();
    if (!v) return;
    if (v.paused) {
      if (v.currentTime < startTime() || v.currentTime >= endTime() - 0.05) {
        v.currentTime = startTime();
        setVideoCurrentTime(startTime());
      }
      v.play();
      setVideoPlaying(true);
    } else {
      v.pause();
      setVideoPlaying(false);
    }
  };

  const seekVideo = (time: number) => {
    const v = videoRef();
    if (!v) return;
    v.currentTime = time;
    setVideoCurrentTime(time);
  };

  const handleCaptureFrame = async (asPhoto: boolean) => {
    const data = cutVideoData();
    const v = videoRef();
    if (!data) return;
    setIsCapturing(true);
    try {
      let imageDataB64: string | undefined;
      if (v && v.videoWidth > 0 && v.videoHeight > 0) {
        try {
          const canvas = document.createElement('canvas');
          canvas.width = v.videoWidth;
          canvas.height = v.videoHeight;
          const ctx = canvas.getContext('2d');
          if (ctx) {
            ctx.drawImage(v, 0, 0, v.videoWidth, v.videoHeight);
            const dataUrl = canvas.toDataURL('image/jpeg', 0.92);
            imageDataB64 = dataUrl.split(',')[1];
          }
        } catch (e) {
          console.warn('Canvas frame capture fallback to server FFmpeg', e);
        }
      }
      if (data.campaignId) {
        await captureVideoFrame(
          data.campaignId,
          data.fileName || '',
          videoCurrentTime(),
          asPhoto,
          imageDataB64
        );
      } else if (data.returnToDirectMessage && imageDataB64) {
        if (asPhoto) {
          showToast('Captured frame as photo attachment!', 'success');
        } else {
          showToast('Updated video preview thumbnail from frame!', 'success');
        }
      } else if (data.returnToCreateCampaign && imageDataB64) {
        if (asPhoto) {
          showToast('Captured frame as photo attachment!', 'success');
        } else {
          showToast('Updated video preview thumbnail from frame!', 'success');
        }
      }
    } finally {
      setIsCapturing(false);
    }
  };

  const handleTrimVideo = async () => {
    const data = cutVideoData();
    const v = videoRef();
    if (!data) return;
    if (v) {
      v.pause();
      setVideoPlaying(false);
    }
    setIsTrimming(true);
    try {
      if (data.onTrim) {
        await data.onTrim(data.videoUrl, '', selectedDuration());
        if (activeModal()?.type === 'cut_video') {
          if (data.returnToDirectMessage) {
            setActiveModal({
              type: 'direct_message',
              preserveState: true
            });
          } else if (data.returnToCreateCampaign) {
            setActiveModal({
              type: 'create_campaign',
              preserveState: true
            });
          } else {
            setActiveModal(null);
          }
        }
      } else if (data.campaignId) {
        const ok = await trimVideoAttachment(
          data.campaignId,
          data.fileName || '',
          startTime(),
          endTime(),
          videoMuted(),
          videoPreserveHd()
        );
        if (ok) {
          setActiveModal(null);
        }
      }
    } finally {
      setIsTrimming(false);
    }
  };

  /** "0:07.4": tenths matter when trimming short clips. */
  const formatPrecise = (s: number) => {
    const m = Math.floor(s / 60);
    const sec = s - m * 60;
    return `${m}:${sec < 10 ? '0' : ''}${sec.toFixed(1)}`;
  };
  const pct = (t: number) => `${(t / (videoDuration() || 1)) * 100}%`;
  const isPreset = (sec: number) => {
    const dur = videoDuration();
    return startTime() < 0.05 && Math.abs(endTime() - Math.min(sec, dur)) < 0.05;
  };
  const applyPreset = (sec: number) => {
    setStartTime(0);
    setEndTime(Math.min(sec, videoDuration()));
    seekVideo(0);
  };
  /**
   * 15s, 30s and 60s always show; ones not shorter than the video are disabled (they would
   * equal Full), so the choice stays visible on short clips. Then Full (`Infinity`).
   */
  const presetOptions = () => [
    ...PRESETS.map((p) => {
      const tooLong = p.sec >= videoDuration();
      return {
        value: p.sec,
        label: p.label,
        disabled: tooLong,
        title: tooLong ? `The video is only ${Math.round(videoDuration() * 10) / 10}s long` : p.hint
      };
    }),
    { value: Infinity, label: 'Full', title: 'The whole video' }
  ];
  // Disabled presets cover the whole clip like Full; only enabled ones can light up.
  const activePreset = () =>
    presetOptions().find((o) => !('disabled' in o && o.disabled) && isPreset(o.value))?.value ??
    null;

  /** Arrow keys nudge a focused handle by 0.1 s (Shift: 1 s); Home/End jump to its limit. */
  const handleKey = (e: KeyboardEvent, which: 'start' | 'end') => {
    const dur = videoDuration();
    const step = e.shiftKey ? 1 : 0.1;
    const cur = which === 'start' ? startTime() : endTime();
    const min = which === 'start' ? 0 : startTime() + MIN_SPAN;
    const max = which === 'start' ? endTime() - MIN_SPAN : dur;
    let next: number;
    if (e.key === 'ArrowLeft' || e.key === 'ArrowDown') next = cur - step;
    else if (e.key === 'ArrowRight' || e.key === 'ArrowUp') next = cur + step;
    else if (e.key === 'Home') next = min;
    else if (e.key === 'End') next = max;
    else return;
    e.preventDefault();
    next = Math.max(min, Math.min(max, next));
    if (which === 'start') setStartTime(next);
    else setEndTime(next);
    seekVideo(next);
  };

  /** Drags one handle; the pointer stays captured on it until release. */
  const dragHandle = (e: PointerEvent, which: 'start' | 'end') => {
    e.stopPropagation();
    const target = e.currentTarget as HTMLElement;
    target.setPointerCapture(e.pointerId);
    const track = target.parentElement;
    if (!track) return;
    const rect = track.getBoundingClientRect();
    const onMove = (ev: PointerEvent) => {
      const dur = videoDuration() || 0;
      const t = Math.max(0, Math.min(1, (ev.clientX - rect.left) / rect.width)) * dur;
      const next =
        which === 'start'
          ? Math.max(0, Math.min(t, endTime() - MIN_SPAN))
          : Math.min(dur, Math.max(t, startTime() + MIN_SPAN));
      if (which === 'start') setStartTime(next);
      else setEndTime(next);
      seekVideo(next);
    };
    const onUp = () => {
      target.removeEventListener('pointermove', onMove);
      target.removeEventListener('pointerup', onUp);
      target.removeEventListener('pointercancel', onUp);
    };
    target.addEventListener('pointermove', onMove);
    target.addEventListener('pointerup', onUp);
    target.addEventListener('pointercancel', onUp);
  };

  /** Set once the selection actually moved, so the click that ends a drag doesn't seek. */
  let windowDragged = false;
  /** Drags the whole selection, keeping its length. */
  const dragWindow = (e: PointerEvent) => {
    e.stopPropagation();
    const target = e.currentTarget as HTMLElement;
    try {
      target.setPointerCapture(e.pointerId);
    } catch {}
    const track = target.parentElement;
    if (!track) return;
    const rect = track.getBoundingClientRect();
    const startX = e.clientX;
    const dur = videoDuration() || 1;
    const span = endTime() - startTime();
    const initialStart = startTime();
    windowDragged = false;
    const onMove = (ev: PointerEvent) => {
      if (Math.abs(ev.clientX - startX) < 3 && !windowDragged) return;
      windowDragged = true;
      const delta = ((ev.clientX - startX) / rect.width) * dur;
      const s = Math.max(0, Math.min(dur - span, initialStart + delta));
      setStartTime(s);
      setEndTime(s + span);
      seekVideo(s);
    };
    const onUp = () => {
      target.removeEventListener('pointermove', onMove);
      target.removeEventListener('pointerup', onUp);
      target.removeEventListener('pointercancel', onUp);
    };
    target.addEventListener('pointermove', onMove);
    target.addEventListener('pointerup', onUp);
    target.addEventListener('pointercancel', onUp);
  };

  const LABEL = 'text-[11px] text-[#8696a0] font-medium';

  return (
    <div class="space-y-3">
      {/* File line */}
      <div class="flex items-center gap-2.5 min-w-0 text-xs">
        <div class="w-8 h-8 rounded-lg bg-[#00a884]/15 border border-[#00a884]/30 text-[#00a884] flex items-center justify-center shrink-0">
          <Film size={15} />
        </div>
        <div class="min-w-0">
          <strong class="text-[#e9edef] font-semibold truncate block">
            {props.data.fileName || 'Video'}
          </strong>
          <span class="text-[11px] text-[#8696a0] block truncate">
            <Show when={videoDuration() > 0} fallback="Loading video…">
              {formatTime(videoDuration())} long. The cut is re-encoded as H.264 for WhatsApp.
            </Show>
          </span>
        </div>
      </div>

      {/* Player with its controls underneath, so nothing covers the picture */}
      <div class="rounded-xl overflow-hidden border border-[#2a3942] bg-black">
        <div class="flex items-center justify-center h-[min(32vh,280px)] min-h-40">
          <video
            ref={setVideoRef}
            src={props.data.videoUrl}
            class="max-h-full max-w-full object-contain"
            crossorigin="anonymous"
            onLoadedMetadata={onVideoLoaded}
            onClick={togglePlay}
            onTimeUpdate={(e) => {
              const v = e.currentTarget as HTMLVideoElement;
              const cur = v.currentTime;
              setVideoCurrentTime(cur);
              if (videoPlaying() && cur >= endTime()) {
                v.currentTime = startTime();
                setVideoCurrentTime(startTime());
              }
            }}
            onPlay={() => setVideoPlaying(true)}
            onPause={() => setVideoPlaying(false)}
            onEnded={() => {
              const v = videoRef();
              if (v) {
                v.currentTime = startTime();
                setVideoCurrentTime(startTime());
              }
              setVideoPlaying(false);
            }}
          />
        </div>
        <div class="flex items-center justify-between gap-2 flex-wrap px-2.5 py-2 bg-[#111b21] border-t border-[#2a3942]">
          <div class="flex items-center gap-2">
            <button
              type="button"
              class="w-8 h-8 p-0! rounded-full! flex items-center justify-center border-none! bg-[#00a884]! text-[#0b141a]! hover:bg-[#02906f]! cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-white/70"
              onClick={togglePlay}
              aria-label={videoPlaying() ? 'Pause' : 'Play selection'}
              title={videoPlaying() ? 'Pause' : 'Play the selection (loops)'}
            >
              <Show
                when={videoPlaying()}
                fallback={<Play size={14} fill="currentColor" class="ml-0.5" />}
              >
                <Pause size={14} fill="currentColor" />
              </Show>
            </button>
            <button
              type="button"
              aria-pressed={videoMuted() ? 'false' : 'true'}
              class={`${GHOST_BTN} h-8! ${
                videoMuted() ? 'text-[#f15c6d]! border-[#f15c6d]/40! bg-[#f15c6d]/10!' : ''
              }`}
              onClick={() => {
                const v = videoRef();
                if (!v) return;
                const next = !v.muted;
                v.muted = next;
                setVideoMuted(next);
              }}
              title={
                videoMuted()
                  ? 'Audio will be removed from the cut. Click to keep it.'
                  : 'Audio is kept in the cut. Click to remove it.'
              }
            >
              <Show when={videoMuted()} fallback={<Volume2 size={13} />}>
                <VolumeX size={13} />
              </Show>
              <span>{videoMuted() ? 'No audio' : 'Audio'}</span>
            </button>
            <span class="font-mono text-[11px] text-[#e9edef] tabular-nums">
              {formatTime(videoCurrentTime())}
              <span class="text-[#8696a0]"> / {formatTime(videoDuration())}</span>
            </span>
          </div>
          <div class="flex items-center gap-1.5">
            <button
              type="button"
              disabled={isCapturing()}
              class={GHOST_BTN}
              title="Attach the current frame as a photo"
              onClick={() => handleCaptureFrame(true)}
            >
              <Camera size={13} />
              <span>Extract photo</span>
            </button>
            <button
              type="button"
              disabled={isCapturing()}
              class={GHOST_BTN}
              title="Use the current frame as the video's cover"
              onClick={() => handleCaptureFrame(false)}
            >
              <ImageIcon size={13} />
              <span>Set cover</span>
            </button>
          </div>
        </div>
      </div>

      {/* Trim */}
      <div class="bg-[#111b21] border border-[#2a3942] rounded-xl p-3 space-y-2.5">
        <div class="flex items-center justify-between gap-2 flex-wrap">
          <div class="flex items-center gap-2 text-xs min-w-0">
            <span class="font-semibold text-[#e9edef] flex items-center gap-1.5">
              <Scissors size={13} class="text-[#00a884]" />
              Trim
            </span>
            <span class="font-mono text-[11px] text-[#8696a0] tabular-nums">
              {formatPrecise(startTime())} to {formatPrecise(endTime())}
            </span>
            <span class="px-2 py-0.5 rounded-full text-[10.5px] font-mono font-bold bg-[#00a884]/15 text-[#00a884] border border-[#00a884]/30 tabular-nums">
              {selectedDuration().toFixed(1)} s
            </span>
          </div>
          <div class="flex items-center gap-1.5">
            <Segmented
              label="Length preset"
              options={presetOptions()}
              value={activePreset()}
              onChange={applyPreset}
            />
            <button
              type="button"
              aria-pressed={videoPreserveHd() ? 'true' : 'false'}
              disabled={!canHd()}
              class={`h-8 px-2.5 rounded-lg! text-[11px]! font-bold! flex items-center gap-1 cursor-pointer border! transition-colors outline-none focus-visible:ring-2 focus-visible:ring-accent/70 disabled:opacity-40 disabled:cursor-default ${toggleState(
                videoPreserveHd()
              )}`}
              onClick={() => setVideoPreserveHd(!videoPreserveHd())}
              title={
                !canHd()
                  ? `This video is ${SD_VIDEO_SHORT_SIDE}p or smaller, so it is always sent in standard quality.`
                  : videoPreserveHd()
                    ? 'Sent in HD at the original resolution. Click for standard quality (480p, smaller file).'
                    : `Standard quality: scaled down to ${SD_VIDEO_SHORT_SIDE}p. Click to keep HD.`
              }
            >
              <Show when={videoPreserveHd()}>
                <Check size={11} stroke-width={3} />
              </Show>
              <span>HD</span>
            </button>
          </div>
        </div>

        {/* Filmstrip: click to seek, drag a handle to trim, drag the selection to slide it */}
        <div
          class="relative h-14 bg-[#0b141a] rounded-lg border border-[#2a3942] overflow-hidden select-none cursor-pointer touch-none"
          onClick={(e) => {
            const rect = e.currentTarget.getBoundingClientRect();
            const p = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
            seekVideo(p * videoDuration());
          }}
        >
          <div class="absolute inset-0 flex pointer-events-none">
            <For each={filmstripFrames()}>
              {(frame) => (
                <div class="flex-1 h-full overflow-hidden">
                  <img src={frame} alt="" class="w-full h-full object-cover" />
                </div>
              )}
            </For>
          </div>
          <div
            class="absolute inset-y-0 left-0 bg-black/70 pointer-events-none"
            style={{ width: pct(startTime()) }}
          />
          <div
            class="absolute inset-y-0 right-0 bg-black/70 pointer-events-none"
            style={{ width: `calc(100% - ${pct(endTime())})` }}
          />
          <div
            class="absolute inset-y-0 border-y-2 border-[#00a884] cursor-grab active:cursor-grabbing"
            style={{ left: pct(startTime()), width: pct(endTime() - startTime()) }}
            onPointerDown={dragWindow}
            onClick={(e) => {
              // A plain click inside the selection seeks (the track handles it); a drag doesn't.
              if (windowDragged) e.stopPropagation();
            }}
            title="Drag to slide the selection"
          />
          <div
            role="slider"
            tabindex="0"
            aria-label="Trim start"
            aria-valuemin={0}
            aria-valuemax={Math.max(0, endTime() - MIN_SPAN)}
            aria-valuenow={startTime()}
            aria-valuetext={formatPrecise(startTime())}
            class="absolute inset-y-0 w-3.5 bg-[#00a884] rounded-l-md flex items-center justify-center cursor-ew-resize outline-none focus-visible:ring-2 focus-visible:ring-white touch-none"
            style={{ left: pct(startTime()) }}
            onPointerDown={(e) => dragHandle(e, 'start')}
            onKeyDown={(e) => handleKey(e, 'start')}
            onClick={(e) => e.stopPropagation()}
          >
            <span class="w-0.5 h-5 bg-[#0b141a] rounded-full" />
          </div>
          <div
            role="slider"
            tabindex="0"
            aria-label="Trim end"
            aria-valuemin={startTime() + MIN_SPAN}
            aria-valuemax={videoDuration()}
            aria-valuenow={endTime()}
            aria-valuetext={formatPrecise(endTime())}
            class="absolute inset-y-0 w-3.5 bg-[#00a884] rounded-r-md flex items-center justify-center cursor-ew-resize outline-none focus-visible:ring-2 focus-visible:ring-white touch-none"
            style={{ left: `calc(${pct(endTime())} - 0.875rem)` }}
            onPointerDown={(e) => dragHandle(e, 'end')}
            onKeyDown={(e) => handleKey(e, 'end')}
            onClick={(e) => e.stopPropagation()}
          >
            <span class="w-0.5 h-5 bg-[#0b141a] rounded-full" />
          </div>
          <div
            class="absolute inset-y-0 w-0.5 -ml-px bg-white shadow-[0_0_6px_rgba(255,255,255,0.9)] pointer-events-none"
            style={{
              left: pct(Math.max(startTime(), Math.min(endTime(), videoCurrentTime())))
            }}
          />
        </div>

        <div class="flex items-center justify-between gap-3 flex-wrap">
          <span class={LABEL}>
            Drag the green handles, or focus one and use the arrow keys (Shift for 1 s steps).
          </span>
          <span class="text-[11px] text-[#8696a0] tabular-nums">
            About <strong class="text-[#e9edef]">{formatFileSize(estSize())}</strong> after
            compression
          </span>
        </div>
      </div>

      {/* Footer */}
      <div class="flex items-center justify-end gap-2.5 pt-3 border-t border-[#222d34]">
        <button
          type="button"
          class="btn-cancel h-8 px-3.5 text-xs font-medium rounded-lg cursor-pointer"
          onClick={props.onClose}
        >
          Cancel
        </button>
        <button
          type="button"
          disabled={isTrimming() || selectedDuration() <= 0}
          class={`${PRIMARY_BTN} h-8!`}
          onClick={handleTrimVideo}
        >
          <Show when={isTrimming()} fallback={<Scissors size={13} />}>
            <RefreshCw size={13} class="animate-spin" />
          </Show>
          <span>{isTrimming() ? 'Trimming…' : `Trim to ${selectedDuration().toFixed(1)} s`}</span>
        </button>
      </div>
    </div>
  );
}

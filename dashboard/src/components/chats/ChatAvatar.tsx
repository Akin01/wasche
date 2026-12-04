import { createSignal, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { chatAvatarUrl, type ChatRef } from '../store';

/** Avatar URLs that failed to load this session: the chat has no picture (or it is offline). */
const [missing, setMissing] = createSignal<ReadonlySet<string>>(new Set());

/** The chat's picture failed to load this session, so it has none (or the number is offline). */
export const avatarMissing = (chat: ChatRef) => missing().has(chatAvatarUrl(chat));

/**
 * A group's or person's profile picture through the avatar proxy, loaded lazily. `fallback` shows
 * while the picture loads and when there is none; a miss is remembered for the session, so the
 * list and the header ask only once per chat.
 */
export default function ChatAvatar(props: {
  chat: ChatRef;
  size: number;
  fallback: JSX.Element;
  class?: JSX.ClassValue;
}) {
  const src = () => chatAvatarUrl(props.chat);
  const [loadedSrc, setLoadedSrc] = createSignal<string | null>(null);
  const loaded = () => loadedSrc() === src();
  return (
    <span
      class="relative shrink-0 inline-flex items-center justify-center"
      style={{ width: `${props.size}px`, height: `${props.size}px` }}
    >
      <Show when={!loaded()}>{props.fallback}</Show>
      <Show when={!missing().has(src())}>
        <img
          src={src()}
          alt=""
          width={props.size}
          height={props.size}
          loading="lazy"
          decoding="async"
          referrerpolicy="no-referrer"
          class={[
            'absolute inset-0 w-full h-full rounded-full object-cover transition-opacity duration-150',
            loaded() ? 'opacity-100' : 'opacity-0',
            props.class ?? ''
          ]}
          onLoad={() => setLoadedSrc(src())}
          onError={() => setMissing((prev) => new Set(prev).add(src()))}
        />
      </Show>
    </span>
  );
}

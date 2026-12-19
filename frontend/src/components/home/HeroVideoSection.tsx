import { useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { Pause, Play } from 'lucide-react';
import { useAuth } from '@/context/AuthContext';

const MOBILE_QUERY = '(max-width: 767px)';
const REDUCED_MOTION_QUERY = '(prefers-reduced-motion: reduce)';

type SaveDataConnection = EventTarget & {
  saveData?: boolean;
};

type NavigatorWithConnection = Navigator & {
  connection?: SaveDataConnection;
};

function shouldUsePosterOnly() {
  if (typeof window === 'undefined') return true;
  if (typeof window.matchMedia !== 'function') return false;
  const connection = (navigator as NavigatorWithConnection).connection;
  return (
    window.matchMedia(MOBILE_QUERY).matches ||
    window.matchMedia(REDUCED_MOTION_QUERY).matches ||
    connection?.saveData === true
  );
}

function FacebookIcon() {
  return (
    <svg viewBox="0 0 24 24" className="hero-action-icon" fill="currentColor" aria-hidden="true">
      <path d="M13.7 21v-8h2.7l.4-3.1h-3.1v-2c0-.9.3-1.5 1.6-1.5H17V3.6c-.8-.1-1.6-.2-2.4-.2-2.4 0-4.1 1.5-4.1 4.2v2.3H7.8V13h2.7v8h3.2Z" />
    </svg>
  );
}

export function HeroVideoSection() {
  const { user } = useAuth();
  const videoRef = useRef<HTMLVideoElement>(null);
  const [posterOnly, setPosterOnly] = useState(shouldUsePosterOnly);
  const [paused, setPaused] = useState(false);

  useEffect(() => {
    if (typeof window.matchMedia !== 'function') return undefined;
    const mobileQuery = window.matchMedia(MOBILE_QUERY);
    const motionQuery = window.matchMedia(REDUCED_MOTION_QUERY);
    const connection = (navigator as NavigatorWithConnection).connection;
    const updatePreference = () => setPosterOnly(shouldUsePosterOnly());

    mobileQuery.addEventListener('change', updatePreference);
    motionQuery.addEventListener('change', updatePreference);
    connection?.addEventListener('change', updatePreference);

    return () => {
      mobileQuery.removeEventListener('change', updatePreference);
      motionQuery.removeEventListener('change', updatePreference);
      connection?.removeEventListener('change', updatePreference);
    };
  }, []);

  const togglePlayback = async () => {
    const video = videoRef.current;
    if (!video) return;

    if (paused) {
      try {
        await video.play();
        setPaused(false);
      } catch {
        setPaused(true);
      }
    } else {
      video.pause();
      setPaused(true);
    }
  };

  return (
    <section className="theme-stage hero-video-section" aria-labelledby="hero-title" data-slot="hero-video-section">
      <picture className="hero-media hero-poster">
        <source media={MOBILE_QUERY} srcSet="/media/hero-poster-mobile.jpg" />
        <img src="/media/hero-poster.jpg" alt="" aria-hidden="true" />
      </picture>

      {!posterOnly ? (
        <video
          ref={videoRef}
          className="hero-media"
          autoPlay
          muted
          loop
          playsInline
          preload="metadata"
          poster="/media/hero-poster.jpg"
          aria-hidden="true"
        >
          <source src="/media/hero-loop.webm" type="video/webm" />
          <source src="/media/hero-loop.mp4" type="video/mp4" />
        </video>
      ) : null}

      <div className="glass-dark hero-content-panel">
        <h1 id="hero-title" className="hero-title">FCAJ Da Nang</h1>
        <p className="hero-intro">
          The AWS community in Da Nang for builders learning cloud and AI together. Join meetups, workshops and the First Cloud AI Journey.
        </p>
        <div className="hero-actions">
          <Link className="hero-action hero-action-primary" to={user ? '/events' : '/register'} data-slot="hero-primary-action">
            {user ? 'Browse events' : 'Create account'}
          </Link>
          <a
            className="hero-action hero-action-secondary"
            href="https://www.facebook.com/groups/1829595901579920"
            target="_blank"
            rel="noopener noreferrer"
            data-slot="hero-facebook-action"
          >
            <FacebookIcon />
            FCAJ Da Nang
            <span className="sr-only"> (opens in a new tab)</span>
          </a>
        </div>
      </div>

      {!posterOnly ? (
        <button
          type="button"
          className="hero-playback-toggle"
          data-slot="hero-playback-toggle"
          aria-label={paused ? 'Play background video' : 'Pause background video'}
          aria-pressed={paused}
          onClick={() => void togglePlayback()}
        >
          {paused ? <Play aria-hidden="true" /> : <Pause aria-hidden="true" />}
        </button>
      ) : null}
    </section>
  );
}

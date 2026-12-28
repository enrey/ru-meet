'use client';

import { cn } from '@/lib/utils';
import styles from './Robot.module.css';

export type RobotPart = 'ears' | 'terms' | 'brain' | 'eyes' | 'mouth' | 'hands';

export const ROBOT_VIEW = { width: 500, height: 530 };

export const ROBOT_ANCHORS: Record<RobotPart, { x: number; y: number }> = {
  brain: { x: 250, y: 58 },
  ears: { x: 40, y: 236 },
  terms: { x: 460, y: 236 },
  eyes: { x: 330, y: 206 },
  mouth: { x: 284, y: 296 },
  hands: { x: 150, y: 424 },
};

interface RobotProps {
  active: RobotPart | null;
  onActivate: (part: RobotPart | null) => void;
  onPick: (part: RobotPart) => void;
  className?: string;
}

const BRAIN_LOBES = [
  [150, 112, 24], [164, 86, 25], [190, 68, 26], [220, 56, 27], [252, 52, 28], [284, 56, 27], [314, 68, 26],
  [338, 88, 25], [350, 112, 24], [186, 104, 32], [230, 92, 36], [272, 92, 36], [314, 104, 32],
];
const BRAIN_FOLDS = [
  'M250 30C242 46 258 58 248 74S256 98 248 126',
  'M152 100C168 92 174 106 188 98S198 78 212 86',
  'M182 58C188 74 204 66 210 78S230 76 234 62',
  'M168 126C176 112 196 124 206 110S228 116 230 102',
  'M348 100C332 92 326 106 312 98S302 78 288 86',
  'M318 58C312 74 296 66 290 78S270 76 266 62',
];
const BRAIN_CIRCUITS = ['M184 112H222V126', 'M270 126V98H286V72', 'M330 88L308 110V126'];

export function Robot({ active, onActivate, onPick, className }: RobotProps) {
  const part = (name: RobotPart, ...classes: string[]) => ({
    'data-part': name,
    className: cn(classes, active === name && styles.on),
    onMouseEnter: () => onActivate(name),
    onMouseLeave: () => onActivate(null),
    onClick: () => onPick(name),
  });

  return (
    <svg viewBox={`0 0 ${ROBOT_VIEW.width} ${ROBOT_VIEW.height}`} className={cn(styles.robot, className)} aria-hidden="true">
      <defs>
        <radialGradient id="robot-shell" cx="34%" cy="22%" r="85%">
          <stop offset="0" stopColor="#ffffff" />
          <stop offset=".45" stopColor="#f1eef3" />
          <stop offset=".8" stopColor="#d5cfdb" />
          <stop offset="1" stopColor="#b3abc0" />
        </radialGradient>
        <radialGradient id="robot-hand" cx="36%" cy="26%" r="80%">
          <stop offset="0" stopColor="#ffffff" />
          <stop offset=".6" stopColor="#ebe7ee" />
          <stop offset="1" stopColor="#bdb5c9" />
        </radialGradient>
        <radialGradient id="robot-visor" cx="40%" cy="20%" r="95%">
          <stop offset="0" stopColor="#2c2f63" />
          <stop offset=".45" stopColor="#15173a" />
          <stop offset="1" stopColor="#090a1e" />
        </radialGradient>
        <linearGradient id="robot-ear" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#5fd6c4" />
          <stop offset=".45" stopColor="#23a897" />
          <stop offset="1" stopColor="#0c6b63" />
        </linearGradient>
        <radialGradient id="robot-brain" gradientUnits="userSpaceOnUse" cx="215" cy="48" r="150">
          <stop offset="0" stopColor="#e2bcff" />
          <stop offset=".55" stopColor="#b77af0" />
          <stop offset="1" stopColor="#8347cf" />
        </radialGradient>
        <radialGradient id="robot-halo">
          <stop offset="0" stopColor="#d8a4ff" stopOpacity=".85" />
          <stop offset="1" stopColor="#b77af0" stopOpacity="0" />
        </radialGradient>
        <linearGradient id="robot-dome" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#ffffff" stopOpacity=".6" />
          <stop offset=".45" stopColor="#c9c6f5" stopOpacity=".16" />
          <stop offset="1" stopColor="#9d97dd" stopOpacity=".42" />
        </linearGradient>
        <linearGradient id="robot-glow" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#8dfff0" />
          <stop offset="1" stopColor="#27dfd0" />
        </linearGradient>
        <filter id="robot-neon" x="-40%" y="-60%" width="180%" height="220%">
          <feGaussianBlur stdDeviation="5" result="blur" />
          <feMerge><feMergeNode in="blur" /><feMergeNode in="SourceGraphic" /></feMerge>
        </filter>
        <filter id="robot-soft" x="-20%" y="-60%" width="140%" height="220%"><feGaussianBlur stdDeviation="9" /></filter>
        <clipPath id="robot-visor-clip"><path d="M250 146C330 146 376 150 392 184C404 222 402 276 388 312C372 340 320 350 250 350S128 340 112 312C98 276 96 222 108 184C124 150 170 146 250 146Z" /></clipPath>
        <clipPath id="robot-brain-clip"><rect x="110" y="0" width="280" height="128" /></clipPath>
      </defs>

      <ellipse cx="250" cy="512" rx="176" ry="13" fill="#5b5480" opacity=".28" filter="url(#robot-soft)" />

      <path d="M156 398C112 410 92 452 100 500C146 522 354 522 400 500C408 452 388 410 344 398Z" fill="url(#robot-shell)" />
      <path d="M104 456C112 428 130 412 152 404M396 456C388 428 370 412 348 404" fill="none" stroke="#3fe0d0" strokeWidth="4" strokeLinecap="round" opacity=".8" />
      <path d="M188 402C182 440 182 480 186 514M312 402C318 440 318 480 314 514" fill="none" stroke="#a79fb6" strokeWidth="1.5" opacity=".55" />
      <circle cx="250" cy="458" r="25" fill="#188f83" stroke="#7fd9cc" strokeWidth="2.5" />
      <path d="M250 439C252 453 255 456 269 458C255 460 252 463 250 477C248 463 245 460 231 458C245 456 248 453 250 439Z" fill="#c8fff6" filter="url(#robot-neon)" />

      <g className={styles.float}>
        <ellipse cx="250" cy="386" rx="72" ry="15" fill="#123e43" />

        <g {...part('ears', styles.earLeft)}>
          <g className={styles.waves} fill="none" stroke="#1fb5a4" strokeWidth="6" strokeLinecap="round">
            <path d="M-6 206C-16 224 -16 250 -6 268" />
            <path d="M-24 192C-40 220 -40 254 -24 282" />
          </g>
          <path d="M82 156C38 150 12 188 12 238S38 324 82 318Z" fill="url(#robot-ear)" />
          <path d="M58 162C76 204 76 268 58 312" fill="none" stroke="#a6fff3" strokeWidth="4" strokeLinecap="round" />
          <path d="M34 186C26 200 23 216 23 232" fill="none" stroke="#ffffff" strokeWidth="6" strokeLinecap="round" opacity=".45" />
        </g>
        <g {...part('terms', styles.earRight)}>
          <g className={styles.waves} fill="none" stroke="#1fb5a4" strokeWidth="6" strokeLinecap="round">
            <path d="M506 206C516 224 516 250 506 268" />
            <path d="M524 192C540 220 540 254 524 282" />
          </g>
          <path d="M418 156C462 150 488 188 488 238S462 324 418 318Z" fill="url(#robot-ear)" />
          <path d="M442 162C424 204 424 268 442 312" fill="none" stroke="#a6fff3" strokeWidth="4" strokeLinecap="round" />
          <path d="M464 184C472 198 475 212 476 226" fill="none" stroke="#ffffff" strokeWidth="5" strokeLinecap="round" opacity=".35" />
        </g>

        <g {...part('brain', styles.brain)}>
          <ellipse className={styles.halo} cx="250" cy="80" rx="190" ry="100" fill="url(#robot-halo)" />
          <path d="M100 132C100 52 164 10 250 10S400 52 400 132Z" fill="#cfcbf3" opacity=".35" />
          <g clipPath="url(#robot-brain-clip)">
            <g fill="#7a3fc4">{BRAIN_LOBES.map(([cx, cy, r]) => <circle key={`${cx}-${cy}`} cx={cx} cy={cy} r={r + 2.5} />)}</g>
            <g fill="url(#robot-brain)">{BRAIN_LOBES.map(([cx, cy, r]) => <circle key={`${cx}-${cy}`} cx={cx} cy={cy} r={r} />)}</g>
            <g fill="none" strokeLinecap="round">
              {BRAIN_FOLDS.map((d) => <path key={d} d={d} stroke="#7d42c8" strokeWidth="5" opacity=".75" />)}
              {BRAIN_FOLDS.map((d) => <path key={d} d={d} stroke="#ecd2ff" strokeWidth="2" opacity=".6" transform="translate(-3 -3)" />)}
              {BRAIN_CIRCUITS.map((d) => <path key={d} d={d} stroke="#f7ecff" strokeWidth="3" opacity=".85" />)}
              {BRAIN_CIRCUITS.map((d) => <path key={d} d={d} className={styles.circuit} stroke="#5ff5ff" strokeWidth="4" />)}
            </g>
            <g fill="#fbf4ff"><circle cx="184" cy="112" r="5" /><circle cx="286" cy="70" r="5" /><circle cx="331" cy="87" r="5" /></g>
            <rect x="274" y="96" width="26" height="24" rx="5" fill="#cfa3f7" stroke="#8a4fd6" strokeWidth="2.5" />
          </g>
          <path d="M100 132C100 52 164 10 250 10S400 52 400 132Z" fill="url(#robot-dome)" stroke="#aaa5d8" strokeWidth="2" strokeOpacity=".7" />
          <path d="M126 92C140 58 166 38 196 28" fill="none" stroke="#fff" strokeWidth="11" strokeLinecap="round" opacity=".75" />
          <path d="M368 76C376 88 381 98 384 110" fill="none" stroke="#fff" strokeWidth="7" strokeLinecap="round" opacity=".6" />
        </g>

        <path d="M250 118C340 118 396 118 420 158C450 210 452 262 434 314C418 360 346 388 250 388S82 360 66 314C48 262 50 210 80 158C104 118 160 118 250 118Z" fill="url(#robot-shell)" />
        <path d="M100 150C128 128 180 126 246 126" fill="none" stroke="#fff" strokeWidth="7" strokeLinecap="round" opacity=".9" />

        <path d="M250 140C334 140 382 144 398 181C411 222 409 279 394 316C376 346 322 357 250 357S124 346 106 316C91 279 89 222 102 181C118 144 166 140 250 140Z" fill="#a69db6" opacity=".55" />
        <path d="M250 146C330 146 376 150 392 184C404 222 402 276 388 312C372 340 320 350 250 350S128 340 112 312C98 276 96 222 108 184C124 150 170 146 250 146Z" fill="url(#robot-visor)" />
        <g clipPath="url(#robot-visor-clip)">
          <path d="M120 176C140 156 176 154 204 154C182 172 156 186 122 214Z" fill="#8f98e8" opacity=".32" />
          <path d="M352 156C372 158 384 168 390 188L372 206C368 186 362 170 344 158Z" fill="#8f98e8" opacity=".3" />
        </g>

        <g {...part('eyes', styles.eyes)}>
          <rect x="140" y="178" width="220" height="82" fill="transparent" />
          <g className={styles.eyeSmile} fill="none" stroke="url(#robot-glow)" strokeWidth="15" strokeLinecap="round" filter="url(#robot-neon)">
            <path d="M150 246C156 214 176 202 192 202S226 214 232 244" />
            <path d="M270 244C276 214 294 202 310 202S344 214 350 246" />
          </g>
          <g className={styles.eyeOpen}>
            <g className={styles.pupils} filter="url(#robot-neon)">
              <rect x="170" y="194" width="44" height="58" rx="22" fill="url(#robot-glow)" />
              <rect x="286" y="194" width="44" height="58" rx="22" fill="url(#robot-glow)" />
              <circle cx="201" cy="211" r="7" fill="#fff" /><circle cx="317" cy="211" r="7" fill="#fff" />
            </g>
          </g>
          <g stroke="#ff9a8d" strokeWidth="6.5" strokeLinecap="round" opacity=".9">
            <path d="M134 284L141 268M149 284L156 268M164 284L171 268M329 284L336 268M344 284L351 268M359 284L366 268" />
          </g>
        </g>

        <g {...part('mouth', styles.mouth)}>
          <rect x="196" y="272" width="108" height="52" fill="transparent" />
          <path d="M206 284C204 278 210 276 216 279C238 288 262 288 284 279C290 276 296 278 294 284C288 308 270 320 250 320S212 308 206 284Z" fill="url(#robot-glow)" filter="url(#robot-neon)" />
          <path className={styles.tongue} d="M222 307C232 296 268 296 278 307C270 315 260 318 250 318S230 315 222 307Z" fill="#ff8f9c" />
        </g>
      </g>

      <g {...part('hands', styles.handLeft)}>
        <path d="M112 500C96 466 116 420 152 408C176 402 196 420 194 444C190 482 160 512 132 512C122 512 116 508 112 500Z" fill="url(#robot-shell)" />
        <path d="M146 416C164 414 184 430 188 452" fill="none" stroke="#17958a" strokeWidth="7" strokeLinecap="round" />
        <path d="M146 400C140 376 160 360 182 362C206 364 222 384 216 408C212 432 190 446 170 438C154 432 148 418 146 400Z" fill="url(#robot-hand)" />
      </g>
      <g {...part('hands', styles.handRight)}>
        <path d="M388 500C404 466 384 420 348 408C324 402 304 420 306 444C310 482 340 512 368 512C378 512 384 508 388 500Z" fill="url(#robot-shell)" />
        <path d="M354 416C336 414 316 430 312 452" fill="none" stroke="#17958a" strokeWidth="7" strokeLinecap="round" />
        <g className={styles.pencil}>
          <path d="M246 470L254 450L330 372L343 384L266 462Z" fill="#f9a8d4" stroke="#be185d" strokeWidth="2.5" strokeLinejoin="round" />
          <path d="M246 470L254 450L266 462Z" fill="#4a1030" />
        </g>
        <path d="M354 400C360 376 340 360 318 362C294 364 278 384 284 408C288 432 310 446 330 438C346 432 352 418 354 400Z" fill="url(#robot-hand)" />
      </g>
    </svg>
  );
}

'use client';

const TICKS = 41;
const SWEEP = 270;
const CENTER = 70;
const MEMORY_RADIUS = 47;
const MEMORY_LENGTH = (2 * Math.PI * MEMORY_RADIUS * SWEEP) / 360;
const WARNING = '#FFB020';

interface DialProps {
  label: string;
  usage: number;
  memory: number;
  color: string;
}

export function Dial({ label, usage, memory, color }: DialProps) {
  const lit = usage < 1 ? 0 : Math.max(1, Math.round((usage / 100) * TICKS));

  return (
    <svg viewBox="0 0 140 140" className="block w-full" aria-hidden="true">
      {Array.from({ length: TICKS }, (_, index) => (
        <line
          key={index}
          x1={CENTER}
          y1={5}
          x2={CENTER}
          y2={index % 10 === 0 ? 17 : 14}
          stroke={index < lit ? color : '#3A3E45'}
          strokeWidth={3}
          strokeLinecap="round"
          transform={`rotate(${-SWEEP / 2 + (SWEEP / (TICKS - 1)) * index} ${CENTER} ${CENTER})`}
          className="motion-safe:transition-[stroke] motion-safe:duration-500"
        />
      ))}
      <g fill="none" strokeWidth={5} strokeLinecap="round" transform={`rotate(135 ${CENTER} ${CENTER})`}>
        <circle cx={CENTER} cy={CENTER} r={MEMORY_RADIUS} stroke="#23272C" strokeDasharray={`${MEMORY_LENGTH} 999`} />
        <circle
          cx={CENTER}
          cy={CENTER}
          r={MEMORY_RADIUS}
          stroke={memory >= 0.92 ? WARNING : color}
          strokeOpacity={0.6}
          strokeDasharray={`${MEMORY_LENGTH * Math.min(memory, 1)} 999`}
          className="motion-safe:transition-[stroke-dasharray] motion-safe:duration-700"
        />
      </g>
      <text x={CENTER} y={CENTER + 9} textAnchor="middle" fill="#F2F0E8" className="text-[30px] font-bold tabular-nums">
        {Math.round(usage)}
        <tspan fill="#8C8D91" className="text-[14px] font-semibold">%</tspan>
      </text>
      <text x={CENTER} y={CENTER + 60} textAnchor="middle" fill={color} className="text-[13px] font-bold tracking-wider">{label}</text>
    </svg>
  );
}

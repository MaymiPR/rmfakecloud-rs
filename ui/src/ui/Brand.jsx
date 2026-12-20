// The owner's own projects' icons, the same drawings as in each project's repository (docs/branding/<name>-icon.svg in
// MaymiPR/rmObsidian, MaymiPR/rmPaprika and this one; the power sign and three presses of xovi-tripletap-rs's
// docs/branding banner; rmKeepAwake's docs/branding/rmkeepawake-icon.svg): a tablet with the project's sign on its colour.
// Tailscale is not the owner's project: its row has a drawing of our own, a small network of dots, not Tailscale's
// mark. Each has its own background, so it reads the same in light and dark. A kit row, fold or empty state takes one by its name as `icon`.
const TABLET = <rect x="19" y="7" width="58" height="82" rx="11" stroke="#FFFFFF" strokeWidth="5" />;

const BRANDS = {
  rmobsidian: {
    colour: "#5B45C9",
    sign: (
      <>
        {TABLET}
        <path d="M49.5 23.5 L63 44.5 L56.5 70 L41 72.5 L33 48.5 Z" fill="#FFFFFF" stroke="#FFFFFF" strokeWidth="4" strokeLinejoin="round" />
        <path d="M47.5 51 L49.9 18.5 M47.5 51 L58.6 74.5 M47.5 51 L28.1 47.7" stroke="#5B45C9" strokeWidth="2.6" />
      </>
    ),
  },
  rmpaprika: {
    colour: "#C2301C",
    sign: (
      <>
        {TABLET}
        <path d="M40 41 C34 45 33 55 38 63 C43 70.5 52 74 62.5 73 C57 68 54.5 62 54.5 54 C54.5 46.5 52.5 41 47.5 39.5 C44.5 38.6 42 39.5 40 41 Z" fill="#FFFFFF" stroke="#FFFFFF" strokeWidth="3" strokeLinejoin="round" />
        <path d="M44.5 38.5 C44 33.5 46 29.5 51 27.5" stroke="#FFFFFF" strokeWidth="5" strokeLinecap="round" />
        <path d="M40.5 50 C40 55 42 60 45.5 63.5" stroke="#C2301C" strokeWidth="2.4" strokeLinecap="round" />
      </>
    ),
  },
  tripletap: {
    colour: "#1E8C75",
    sign: (
      <>
        {TABLET}
        <path d="M40.5 33.5 a12 12 0 1 0 15 0" stroke="#FFFFFF" strokeWidth="4.5" strokeLinecap="round" />
        <line x1="48" y1="27" x2="48" y2="41" stroke="#FFFFFF" strokeWidth="4.5" strokeLinecap="round" />
        <circle cx="38" cy="70" r="3.5" fill="#FFFFFF" />
        <circle cx="48" cy="70" r="3.5" fill="#FFFFFF" />
        <circle cx="58" cy="70" r="3.5" fill="#FFFFFF" />
      </>
    ),
  },
  rmkeepawake: {
    colour: "#B8650A",
    sign: (
      <>
        {TABLET}
        <circle cx="48" cy="48" r="9" fill="#FFFFFF" />
        <path d="M62 48H68M34 48H28M48 34V28M48 62V68M57.9 57.9L62.1 62.1M38.1 38.1L33.9 33.9M57.9 38.1L62.1 33.9M38.1 57.9L33.9 62.1" stroke="#FFFFFF" strokeWidth="4.5" strokeLinecap="round" />
      </>
    ),
  },
  tailscale: {
    colour: "#3E4C63",
    sign: (
      <>
        {TABLET}
        <path d="M48 50 L48 31 M48 50 L33 63 M48 50 L63 63 M48 31 L33 63 M33 63 L63 63 M63 63 L48 31" stroke="#FFFFFF" strokeWidth="2.6" strokeOpacity="0.7" />
        <circle cx="48" cy="50" r="5.5" fill="#FFFFFF" />
        <circle cx="48" cy="31" r="4.5" fill="#FFFFFF" />
        <circle cx="33" cy="63" r="4.5" fill="#FFFFFF" />
        <circle cx="63" cy="63" r="4.5" fill="#FFFFFF" />
      </>
    ),
  },
  // the converter (rmConverter) is installed by this server from the release it pins, so it has this repository's icon
  rmfakecloud: {
    colour: "#2447B8",
    sign: (
      <>
        {TABLET}
        <path d="M36.5 63.5 H59.5 A8.5 8.5 0 0 0 60.6 46.6 A12 12 0 0 0 37.6 43.2 A10.2 10.2 0 0 0 36.5 63.5 Z" fill="#FFFFFF" />
      </>
    ),
  },
};

export const isBrand = (name) => Object.hasOwn(BRANDS, name || "");

export default function Brand({ name, size = 32 }) {
  const b = BRANDS[name];
  return (
    <svg className="brand-icon" viewBox="0 0 124.68 124.68" width={size} height={size} fill="none" aria-hidden="true" data-brand={name}>
      <rect width="124.68" height="124.68" rx="28.55" fill={b.colour} />
      <g transform="translate(14.34 14.34)">{b.sign}</g>
    </svg>
  );
}

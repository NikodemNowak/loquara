import { useState } from "react";

import { scenes } from "./scenes";
import "./gallery.css";
import { SIZES, sceneUrl } from "./sizes";

const OPTIONS = { lang: ["pl", "en"], theme: ["dark", "light"], size: ["default", "minimum"] };

export function Gallery() {
  const [current, setCurrent] = useState(scenes[0]);
  const [options, setOptions] = useState({ lang: "pl", theme: "dark", size: "default" });
  const size = SIZES[current.window][options.size === "minimum" ? "minimum" : "default"];
  const url = sceneUrl(current.id, options.lang, options.theme);

  return (
    <div className="gallery">
      <nav>
        {(Object.keys(OPTIONS) as (keyof typeof OPTIONS)[]).map((option) => (
          <select
            key={option}
            aria-label={option}
            value={options[option]}
            onChange={(event) => setOptions({ ...options, [option]: event.target.value })}
          >
            {OPTIONS[option].map((value) => (
              <option key={value}>{value}</option>
            ))}
          </select>
        ))}
        {scenes.map((scene) => (
          <button
            key={scene.id}
            aria-current={scene === current ? "true" : undefined}
            onClick={() => setCurrent(scene)}
          >
            {scene.id}
          </button>
        ))}
      </nav>
      <main>
        <a href={url} target="_blank" rel="noreferrer">
          {url}
        </a>
        <iframe key={url} src={url} title={current.id} width={size.width} height={size.height} />
      </main>
    </div>
  );
}

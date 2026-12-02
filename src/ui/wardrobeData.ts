/** Built-in Minecraft Skin, Cape & Scenic Wallpaper presets (100% local, zero external dependency). */

export interface SkinPreset {
  id: string;
  name: string;
  model: 'classic' | 'slim';
  category: string;
  url: string;
}

export interface CapePreset {
  id: string;
  name: string;
  category: string;
  url: string;
}

export interface WallpaperPreset {
  id: string;
  name: string;
  url: string;
  accentHint: string;
}

export const SKIN_PRESETS: SkinPreset[] = [
  {
    "id": "snowy-explorer",
    "name": "Snowy Explorer",
    "model": "classic",
    "category": "Winter",
    "url": "/wardrobe/skins/snowy-explorer.png"
  },
  {
    "id": "aurora-valkyrie",
    "name": "Aurora Valkyrie",
    "model": "slim",
    "category": "Winter",
    "url": "/wardrobe/skins/aurora-valkyrie.png"
  },
  {
    "id": "obsidian-knight",
    "name": "Obsidian Knight",
    "model": "classic",
    "category": "Armor",
    "url": "/wardrobe/skins/obsidian-knight.png"
  },
  {
    "id": "cherry-ronin",
    "name": "Cherry Ronin",
    "model": "slim",
    "category": "Style",
    "url": "/wardrobe/skins/cherry-ronin.png"
  },
  {
    "id": "cyber-strider",
    "name": "Cyber Strider",
    "model": "slim",
    "category": "Modern",
    "url": "/wardrobe/skins/cyber-strider.png"
  },
  {
    "id": "crimson-mage",
    "name": "Crimson Mage",
    "model": "classic",
    "category": "Fantasy",
    "url": "/wardrobe/skins/crimson-mage.png"
  },
  {
    "id": "emerald-ranger",
    "name": "Emerald Ranger",
    "model": "classic",
    "category": "Fantasy",
    "url": "/wardrobe/skins/emerald-ranger.png"
  },
  {
    "id": "royal-monarch",
    "name": "Royal Monarch",
    "model": "classic",
    "category": "Fantasy",
    "url": "/wardrobe/skins/royal-monarch.png"
  },
  {
    "id": "ender-phantom",
    "name": "Ender Phantom",
    "model": "slim",
    "category": "Fantasy",
    "url": "/wardrobe/skins/ender-phantom.png"
  },
  {
    "id": "creeper-hoodie",
    "name": "Creeper Hoodie",
    "model": "classic",
    "category": "Modern",
    "url": "/wardrobe/skins/creeper-hoodie.png"
  },
  {
    "id": "frost-fox",
    "name": "Frost Fox",
    "model": "slim",
    "category": "Winter",
    "url": "/wardrobe/skins/frost-fox.png"
  },
  {
    "id": "deep-diver",
    "name": "Deep Diver",
    "model": "classic",
    "category": "Armor",
    "url": "/wardrobe/skins/deep-diver.png"
  },
  {
    "id": "redstone-engineer",
    "name": "Redstone Engineer",
    "model": "classic",
    "category": "Modern",
    "url": "/wardrobe/skins/redstone-engineer.png"
  },
  {
    "id": "astral-pilot",
    "name": "Astral Pilot",
    "model": "slim",
    "category": "Armor",
    "url": "/wardrobe/skins/astral-pilot.png"
  },
  {
    "id": "shadow-shinobi",
    "name": "Shadow Shinobi",
    "model": "slim",
    "category": "Style",
    "url": "/wardrobe/skins/shadow-shinobi.png"
  },
  {
    "id": "sunlit-traveler",
    "name": "Sunlit Traveler",
    "model": "classic",
    "category": "Style",
    "url": "/wardrobe/skins/sunlit-traveler.png"
  }
];

export const CAPE_PRESETS: CapePreset[] = [
  {
    "id": "snowy-borealis",
    "name": "Snowy Borealis",
    "category": "Aurora & Ice",
    "url": "/wardrobe/capes/snowy-borealis.png"
  },
  {
    "id": "migrator-crest",
    "name": "Migrator Crest",
    "category": "Royal & Classic",
    "url": "/wardrobe/capes/migrator-crest.png"
  },
  {
    "id": "cherry-blossom",
    "name": "Cherry Blossom",
    "category": "Elemental",
    "url": "/wardrobe/capes/cherry-blossom.png"
  },
  {
    "id": "dragon-egg",
    "name": "Dragon Egg",
    "category": "Royal & Classic",
    "url": "/wardrobe/capes/dragon-egg.png"
  },
  {
    "id": "emerald-veteran",
    "name": "Emerald Veteran",
    "category": "Royal & Classic",
    "url": "/wardrobe/capes/emerald-veteran.png"
  },
  {
    "id": "golden-crown",
    "name": "Golden Crown",
    "category": "Royal & Classic",
    "url": "/wardrobe/capes/golden-crown.png"
  },
  {
    "id": "nether-blaze",
    "name": "Nether Blaze",
    "category": "Elemental",
    "url": "/wardrobe/capes/nether-blaze.png"
  },
  {
    "id": "sculk-warden",
    "name": "Sculk Warden",
    "category": "Aurora & Ice",
    "url": "/wardrobe/capes/sculk-warden.png"
  },
  {
    "id": "creeper-classic",
    "name": "Creeper Classic",
    "category": "Royal & Classic",
    "url": "/wardrobe/capes/creeper-classic.png"
  },
  {
    "id": "cobalt-star",
    "name": "Cobalt Polar Star",
    "category": "Aurora & Ice",
    "url": "/wardrobe/capes/cobalt-star.png"
  },
  {
    "id": "prismarine-wave",
    "name": "Prismarine Wave",
    "category": "Aurora & Ice",
    "url": "/wardrobe/capes/prismarine-wave.png"
  },
  {
    "id": "redstone-pulse",
    "name": "Redstone Pulse",
    "category": "Elemental",
    "url": "/wardrobe/capes/redstone-pulse.png"
  },
  {
    "id": "amethyst-geode",
    "name": "Amethyst Geode",
    "category": "Elemental",
    "url": "/wardrobe/capes/amethyst-geode.png"
  },
  {
    "id": "copper-oxidized",
    "name": "Oxidized Copper",
    "category": "Elemental",
    "url": "/wardrobe/capes/copper-oxidized.png"
  },
  {
    "id": "sunburst-horizon",
    "name": "Sunburst Horizon",
    "category": "Elemental",
    "url": "/wardrobe/capes/sunburst-horizon.png"
  },
  {
    "id": "frost-monolith",
    "name": "Frost Monolith",
    "category": "Aurora & Ice",
    "url": "/wardrobe/capes/frost-monolith.png"
  }
];

export const WALLPAPER_PRESETS: WallpaperPreset[] = [
  {
    "id": "overworld-dawn",
    "name": "Glacial Fjord",
    "url": "/mc-bg.jpg?v=3",
    "accentHint": "#38bdf8"
  },
  {
    "id": "alpine-dawn",
    "name": "Alpine Dawn",
    "url": "/wallpapers/alpine-dawn.jpg",
    "accentHint": "#0ea5e9"
  },
  {
    "id": "lantern-taiga",
    "name": "Lantern Taiga",
    "url": "/wallpapers/lantern-taiga.jpg",
    "accentHint": "#f59e0b"
  },
  {
    "id": "aurora-peaks",
    "name": "Aurora Peaks",
    "url": "/wallpapers/aurora-peaks.png",
    "accentHint": "#1d446e"
  },
  {
    "id": "cherry-grove",
    "name": "Cherry Grove",
    "url": "/wallpapers/cherry-grove.png",
    "accentHint": "#fb923c"
  },
  {
    "id": "nether-basalt",
    "name": "Nether Basalt",
    "url": "/wallpapers/nether-basalt.png",
    "accentHint": "#b45309"
  },
  {
    "id": "lush-caverns",
    "name": "Lush Caverns",
    "url": "/wallpapers/lush-caverns.png",
    "accentHint": "#091f16"
  },
  {
    "id": "deep-dark",
    "name": "Deep Dark",
    "url": "/wallpapers/deep-dark.png",
    "accentHint": "#030812"
  },
  {
    "id": "ocean-monument",
    "name": "Ocean Monument",
    "url": "/wallpapers/ocean-monument.png",
    "accentHint": "#042f2e"
  }
];

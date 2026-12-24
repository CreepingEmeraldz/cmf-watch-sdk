# Map squares for the figOS Exercises app

The watch can't draw raw map data, so this cuts OpenStreetMap into small squares ahead of time and publishes
them as plain files on GitHub Pages. No server runs, and anyone using the app can read the same files.

## Publish

1. **Settings → Pages → Source: GitHub Actions** (once).
2. **Actions** tab, enable workflows if asked (forks start with them off).
3. **map tiles → Run workflow**, and give the area as `south,west,north,east` in decimal degrees,
   for example `51.48,-0.15,51.54,-0.05`. Separate several areas with `;`.

Each run replaces the whole site, so list every area you want every time. All areas together must be under
1 square degree (about 100 km × 110 km). The site is public: pick a wide area, not one centred on your home.

Map data © OpenStreetMap contributors (ODbL).

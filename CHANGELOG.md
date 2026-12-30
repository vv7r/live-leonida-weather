# Changes

## 0.1.0

The first version.

- The game's weather follows the real weather of a city (Miami by default), from Open-Meteo:
  sun, clouds, overcast, fog, drizzle, rain, heavy rain, thunderstorm.
- The weather is fetched on a thread of its own every 15 minutes; the game never waits for
  the network, and nothing happens when there is none.
- The real wind speed, and, as an option, the game clock on the city's local time.
- The weather is left to the game during a story mission and put back afterwards.
- A page in the Kerosene menu (Addons > Live Leonida Weather) with every setting, in English
  or in French as Kerosene is. A change takes effect at once and is saved.
- A city is typed by its name and looked up; the menu shows the country it was found in.
- Switching the mod off gives the weather back to the game's own cycle.

Tested on GTA VI's Xbox Series build 1.0.2.1 under Vodka Continued, with ViceHook 0.33.0 as
the VISE host and Kerosene 0.15.0. README.md lists what has not been checked yet.

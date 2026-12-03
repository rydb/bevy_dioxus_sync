# Why isn't this in /assets?

dioxus sub-second when last testest(during 0.8.0-alpha3) requires that assets loaded with its asset system to be located in the same crate that they're loaded from. 

If this is ever changed, make a pr to move Themes or other assets into /assets instead of this folder
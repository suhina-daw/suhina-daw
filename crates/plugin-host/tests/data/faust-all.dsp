// A test effect that imports every packaged library through all.lib.
import("all.lib");
os = library("oscillators.lib");
process = os.osc(440) * 0.1;

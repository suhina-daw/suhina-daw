// A gate that is a read-only bargraph, for the host's writable-gate load-error test.
declare role "instrument";
gate = vbargraph("gate", 0, 1);
process = gate;

# The rules of shared memory, and the agents' own notes

With shared memory an agent has one memory, not two (owner, 27 Dec 2026, MCR-783): its launch gets the rules for using it, and its own local notes are off.

Related: [memory.md](memory.md) (the server), [qwen.md](qwen.md) (its defaults file).

**Rules**
- One text, `GUIDE`, for every agent. It stands in the server's instructions before the memory service's own text, and all of our part stays within 2,048 characters: Claude Code cuts there before 2.1.296 (at 4,096 since). OpenCode and Qwen Code pass instructions on whole.
- Codex shows its model only the first line, 250 characters, until a tool search. So the first line says to recall and record, and Codex's launch note carries `GUIDE` itself. The other launch notes get one line; OpenCode has no launch note on Windows, only the instructions.
- The condition is `Launch.memory`, the flag that also adds the server, in an agent that takes it (`takes_memory`). Antigravity, Pi and a local unit's members get no server: they keep their notes and are told nothing. With memory off a launch is what it was before.
- Own notes off, for that launch only and never in the person's files: Claude Code `autoMemoryEnabled` in `--settings` (wins over the person's, not over a managed policy); Codex `memories.use_memories` and `memories.generate_memories` by `-c` (the same); Qwen Code `memory.enableManagedAutoMemory` and `enableManagedAutoDream` in the defaults file, the lowest layer, so the person's own value wins. OpenCode has no memory of its own that we found.
- The condition is the switch, not the sign-in: whether the sign-in holds isn't known until the vault answers, and it can come back during the session.

**Known limits**
- A launch fixes all this. A session that runs while memory is switched keeps what it started with until it restarts: switched off, its tools say so and its own notes stay off; switched on, it keeps its own notes.
- A session started while the sign-in is missing or ended has neither memory. Its server says that memory isn't connected.
- A person's own `developer_instructions` keep our note out of Codex. Then only the first line and what a tool search shows are left.
- A conversation Codex starts so is marked as not to be used for its own memories, and stays so when it is resumed elsewhere.

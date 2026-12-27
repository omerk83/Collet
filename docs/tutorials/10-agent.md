# 10. The agent and outside chats

[Tutorials](README.md)

## A local model

1. Set up Ollama as in [A local model](../manual/agent.md#a-local-model-ollama). With it,
   nothing leaves your computers.
2. **File > New…**, name it `AgentPlate`, **Create**.
3. In the **Agent** panel type `Make a 60 x 40 x 10 mm plate` and press `Enter`.
4. Watch the plan and the cards. Click **Accept**.
5. Ask for one change at a time: `Add a 6 mm hole in the middle of the top face`.
6. Open any feature it made and change it by hand. It is an ordinary feature.

Small local models are slow and often need the request again in simpler words. Claude works
the same way with an API key, and costs money for each request.

## An outside chat (MCP)

1. Keep `AgentPlate` saved and open. If you skipped the local model, save a copy of your
   plate as `AgentPlate`.
2. Connect Claude Desktop or Claude Code as in [MCP](../manual/mcp.md).
3. Ask it: `Read the model tree, then add a 1 mm chamfer to the top edges.`
4. In Collet, click **Apply** when it asks.
5. `Ctrl+Z` takes the change back.

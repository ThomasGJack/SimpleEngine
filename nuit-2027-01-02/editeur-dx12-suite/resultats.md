# Éditeur en DirectX 12 sur la RTX

Moteur 44ef2932c70d, projet circuit 0.2.3.

## Journaux du premier essai

- journal-avec-dxc (2 lignes) :
  - MCP : claude mcp add --transport http simpleengine http://127.0.0.1:7878/mcp --header "Authorization: Bearer JETON" (JETON : jeton du client « claude-code » dans E:\se-bancs\dx12\maison-avec\se\mcp.toml)
  - GPU : NVIDIA GeForce RTX 5070 Ti (Dx12, DiscreteGpu)
- journal-avec-dxc-deuxieme-ouverture (2 lignes) :
  - MCP : claude mcp add --transport http simpleengine http://127.0.0.1:7878/mcp --header "Authorization: Bearer JETON" (JETON : jeton du client « claude-code » dans E:\se-bancs\dx12\maison-avec\se\mcp.toml)
  - GPU : NVIDIA GeForce RTX 5070 Ti (Dx12, DiscreteGpu)
- journal-sans-dxc (2 lignes) :
  - MCP : claude mcp add --transport http simpleengine http://127.0.0.1:7878/mcp --header "Authorization: Bearer JETON" (JETON : jeton du client « claude-code » dans E:\se-bancs\dx12\maison-sans\se\mcp.toml)
  - GPU : NVIDIA GeForce RTX 5070 Ti (Dx12, DiscreteGpu)

## dxcompiler.dll ailleurs sur le PC

- where.exe : C:\VulkanSDK\1.4.363.0\Bin\dxcompiler.dll

## fxc-force

- éditeur prêt : 0.6 s
- open_project : 1.9 s
- screenshot 1 : 52.4 s
- screenshot 2 : 0.1 s
- run : 0.1 s
- pause : 0.1 s
- step : 0.1 s
- screenshot 3 : 0.0 s
- stop : 0.0 s
- DLL chargées : d3d12.dll, d3d12core.dll, d3dcompiler_47.dll, dxcore.dll, dxilconv.dll
- encore ouvert à la fin, fermé par l'essai

```
GPU : NVIDIA GeForce RTX 5070 Ti (Dx12, DiscreteGpu)
[gpu] erreur interne : Validation Error
[gpu] erreur interne : Validation Error
[gpu] erreur interne : Validation Error
[gpu] erreur interne : Validation Error
[gpu] erreur interne : Validation Error
[gpu] erreur interne : Validation Error
[gpu] erreur interne : Validation Error
[gpu] erreur interne : Validation Error
[gpu] erreur interne : Validation Error
[gpu] erreur interne : Validation Error
[gpu] erreur interne : Validation Error
[gpu] erreur validation : Validation Error
[gpu] erreur validation : Validation Error
[gpu] erreur interne : Validation Error
```

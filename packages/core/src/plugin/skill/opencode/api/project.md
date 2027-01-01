# project

## GET /api/project

List known projects. Archived projects are excluded unless archived=true.

Parameters:
- `archived?: "true" | "false"` Set to true to include archived projects.

Returns: `Project[]`

## PATCH /api/project/{projectID}

Update the project canonical directory, display metadata, workspace commands, and experimental managed reference roots.

Body:
- `canonical?: string`
- `name?: string`
- `icon?: Project.Icon`
- `commands?: Project.Commands`
- `experimental?: Project.Experimental`

Returns: `Project`

## Types

- `Project`: `{ id: string; canonical: string; vcs?: string; name?: string; icon?: Project.Icon; commands?: Project.Commands; experimental?: Project.Experimental; time: Project.Time; sandboxes: string[] }`
- `Project.Commands`: `{ start?: string }`
- `Project.Experimental`: `{ references?: Project.ManagedReference[] }`
- `Project.Icon`: `{ url?: string; override?: string; color?: string }`
- `Project.ManagedReference`: `{ name: string; path: string; description?: string }`
- `Project.Time`: `{ created: number; updated: number; active: number; archived?: number }`

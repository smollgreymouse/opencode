import type { DatabaseMigration } from "../migration.js"

const migration: DatabaseMigration.Migration = {
  id: "20261218132513_add_project_references",
  statements: [`ALTER TABLE \`project\` ADD \`references\` text;`],
}

export default migration

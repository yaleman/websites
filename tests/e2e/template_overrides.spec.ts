import path from "node:path";
import { readFile, writeFile } from "node:fs/promises";
import { expect, test } from "@playwright/test";
import {
	addMembership,
	captureResponsiveScreenshot,
	cleanupHarness,
	createAuthenticatedApiContext,
	createAuthenticatedPage,
	createContent,
	createUser,
	expectElementInsetWithinContainer,
	expectNoHorizontalOverflow,
	listAuditEvents,
	setupHarness,
} from "./support";
import { defaultTimeout } from "./global_setup";

const overrideSource = `{% extends "base_template.html" %}
{% block content %}
<article data-site-template="override">{{ title }}</article>
<div>{{ content }}</div>
{% endblock %}`;

test.describe("template overrides", () => {
	test.setTimeout(defaultTimeout);

	test("validates unsaved templates without changing saved output or audit history", async ({
		browser,
	}, testInfo) => {
		const harness = await setupHarness();
		try {
			const subject = "validation-owner";
			await addMembership(harness, await createUser(harness, subject), "owner");
			const editor = "validation-editor";
			await addMembership(harness, await createUser(harness, editor), "editor");
			const contentId = await createContent(harness, {
				pageType: "page",
				title: "Validation Page",
				slug: "validation-page",
				pageContent: "Validation body",
				creatorSub: subject,
				draft: false,
			});

			const { context, page } = await createAuthenticatedPage(browser, harness, subject);
			const sitePath = `/admin/site/${harness.siteId}`;
			const editorPath = `${sitePath}/settings/templates/page.html`;
			const editorUrl = new URL(editorPath, harness.baseUrl).href;
			const partial = path.join(harness.tempRoot, "site_templates", "default", "validation-partial.html");
			await writeFile(partial, "<b>validation partial</b>");

			await page.goto(editorUrl);
			const source = page.getByLabel("Template Source");
			await source.fill(overrideSource);
			await page.getByRole("button", { name: "Save override" }).click();
			await expect(page.locator("[data-clear-query-param='saved']")).toBeVisible();

			const overridePath = path.join(harness.uploadRoot, ".site-template-overrides", harness.siteId, "page.html");
			const before = await readFile(overridePath, "utf8");
			const render = await page.goto(new URL(`${sitePath}/render`, harness.baseUrl).href);
			expect(render?.status()).toBe(200);
			const index = path.join(harness.tempRoot, "rendered", "test", "validation-page", "index.html");
			const renderedBefore = await readFile(index, "utf8");
			const auditBefore = await listAuditEvents(harness, harness.siteId);
			await page.goto(editorUrl);

			const editorRequest = await createAuthenticatedApiContext(harness, editor);
			try {
				const denied = await editorRequest.api.post(`${editorPath}/validate`, {
					form: { source: overrideSource },
				});
				expect(denied.status()).toBe(401);
			} finally {
				await editorRequest.api.dispose();
			}
			const unsupported = await context.request.post(new URL(`${sitePath}/settings/templates/custom.html/validate`, harness.baseUrl).href, {
				form: { source: overrideSource },
			});
			expect(unsupported.status()).toBe(400);

			const draft = `{% extends "base_template.html" %}
{% block content %}{% include "validation-partial.html" %}{% endblock %}`;
			await source.fill(draft);
			const validate = page.getByRole("button", { name: "Validate templates" });
			const diagnostic = page.getByRole("status", { name: "Template validation" });
			await page.setViewportSize({ width: 1280, height: 1200 });
			await validate.click();
			await expect(diagnostic).toContainText("Templates passed structural validation.");
			await expect(source).toHaveValue(draft);
			await expectNoHorizontalOverflow(page);
			await captureResponsiveScreenshot(page, testInfo, "template-validation-desktop");

			await page.setViewportSize({ width: 390, height: 844 });
			const badIncludes = `<p>First line</p>
{% include "${"long".repeat(80)}.html" %}`;
			await source.fill(badIncludes);
			await validate.click();
			await expect(diagnostic).toContainText("Template validation failed.");
			await expect(diagnostic).toContainText("page.html:2:");
			await expect(diagnostic).toContainText("page.html: unsaved draft");
			await expect(source).toHaveValue(badIncludes);
			await expectNoHorizontalOverflow(page);
			await expectElementInsetWithinContainer(diagnostic, diagnostic.locator("pre"), 8);
			await expect(validate).toHaveCount(1);
			await captureResponsiveScreenshot(page, testInfo, "template-validation-narrow");

			const invalidParent = '{% extends "missing-parent.html" %}{% block content %}body{% endblock %}';
			await source.fill(invalidParent);
			await validate.click();
			await expect(diagnostic).toContainText("missing-parent.html");

			const invalidBlock = '{% extends "base_template.html" %}{% block made_up %}body{% endblock %}';
			await source.fill(invalidBlock);
			await validate.click();
			await expect(diagnostic).toContainText("Block `made_up` is not defined");

			await source.fill(`<script id="unsafe-template-source"></script>
{% invalid_tag %}`);
			await validate.click();
			await expect(diagnostic).toContainText("page.html:2:");
			await expect(page.locator("script#unsafe-template-source")).toHaveCount(0);
			expect(await readFile(overridePath, "utf8")).toBe(before);
			expect(await readFile(index, "utf8")).toBe(renderedBefore);
			expect(await listAuditEvents(harness, harness.siteId)).toEqual(auditBefore);

			await page.goto(new URL(`${sitePath}/content/${contentId}/preview`, harness.baseUrl).href);
			await expect(page.locator("[data-site-template=override]")).toHaveText("Validation Page");
			await context.close();
		} finally {
			await cleanupHarness(harness);
		}
	});

	test("saves and resets a per-site page template override", async ({
		browser,
	}) => {
		const harness = await setupHarness();

		try {
			const subject = "template-owner";
			const userId = await createUser(harness, subject);
			await addMembership(harness, userId, "owner");

			const contentId = await createContent(harness, {
				pageType: "page",
				title: "Override Page",
				slug: "override-page",
				pageContent: "Override body",
				creatorSub: subject,
				draft: false,
			});

			const { context, page } = await createAuthenticatedPage(
				browser,
				harness,
				subject,
			);

			await page.goto(
				`https://127.0.0.1:${harness.port}/admin/site/${harness.siteId}/settings`,
				{ waitUntil: "domcontentloaded" },
			);
			await expect(
				page.getByRole("heading", { name: "Template Overrides" }),
			).toBeVisible();
			await expect(page.locator("body")).toContainText("page.html");

			await page.goto(
				`https://127.0.0.1:${harness.port}/admin/site/${harness.siteId}/settings/templates/page.html`,
				{ waitUntil: "domcontentloaded" },
			);
			await expect(
				page.getByRole("heading", { name: "Template Override: page.html" }),
			).toBeVisible();
			await page.getByLabel("Template Source").fill(overrideSource);
			await page.getByRole("button", { name: "Save override" }).click();
			await expect(
				page.locator("[data-clear-query-param='saved']"),
			).toContainText("Template override saved.");

			await page.goto(
				`https://127.0.0.1:${harness.port}/admin/site/${harness.siteId}/content/${contentId}/preview`,
				{ waitUntil: "domcontentloaded" },
			);
			expect(await page.content()).toContain('data-site-template="override"');

			const renderResponse = await page.goto(
				`https://127.0.0.1:${harness.port}/admin/site/${harness.siteId}/render`,
				{ waitUntil: "domcontentloaded" },
			);
			expect(renderResponse?.status()).toBe(200);
			await expect(page.locator("body")).toContainText("Site rendered with");
			const renderedPath = path.join(
				harness.tempRoot,
				"rendered",
				"test",
				"override-page",
				"index.html",
			);
			await expect
				.poll(async () => {
					try {
						return await readFile(renderedPath, "utf8");
					} catch {
						return "";
					}
				})
				.toContain('data-site-template="override"');

			await page.goto(
				`https://127.0.0.1:${harness.port}/admin/site/${harness.siteId}/settings`,
				{ waitUntil: "domcontentloaded" },
			);
			await expect(
				page.getByRole("button", { name: "Reset to inherited" }),
			).toBeVisible();
			page.once("dialog", async (dialog) => {
				expect(dialog.message()).toContain(
					"Reset this template override to the shared template?",
				);
				await dialog.accept();
			});
			await page.getByRole("button", { name: "Reset to inherited" }).click();
			await expect(
				page.locator("[data-clear-query-param='reset']"),
			).toContainText("Template override reset.");

			await page.goto(
				`https://127.0.0.1:${harness.port}/admin/site/${harness.siteId}/content/${contentId}/preview`,
				{ waitUntil: "domcontentloaded" },
			);
			expect(await page.content()).not.toContain(
				'data-site-template="override"',
			);

			await page.goto(
				`https://127.0.0.1:${harness.port}/admin/site/${harness.siteId}/settings/templates/page.html`,
				{ waitUntil: "domcontentloaded" },
			);
			await expect(
				page.getByRole("button", { name: "Reset to inherited" }),
			).toHaveCount(0);

			await page.getByLabel("Template Source").fill(overrideSource);
			await page.getByRole("button", { name: "Save override" }).click();
			await expect(
				page.locator("[data-clear-query-param='saved']"),
			).toContainText("Template override saved.");

			await page.goto(
				`https://127.0.0.1:${harness.port}/admin/site/${harness.siteId}/settings/templates/page.html`,
				{ waitUntil: "domcontentloaded" },
			);
			await expect(
				page.getByRole("button", { name: "Reset to inherited" }),
			).toBeVisible();
			page.once("dialog", async (dialog) => {
				expect(dialog.message()).toContain(
					"Reset this template override to the shared template?",
				);
				await dialog.accept();
			});
			await page.getByRole("button", { name: "Reset to inherited" }).click();
			await expect(
				page.locator("[data-clear-query-param='reset']"),
			).toContainText("Template override reset.");

			await page.goto(
				`https://127.0.0.1:${harness.port}/admin/site/${harness.siteId}/content/${contentId}/preview`,
				{ waitUntil: "domcontentloaded" },
			);
			expect(await page.content()).not.toContain(
				'data-site-template="override"',
			);

			await page.goto(
				`https://127.0.0.1:${harness.port}/admin/site/${harness.siteId}/settings/templates/page.html`,
				{ waitUntil: "domcontentloaded" },
			);
			await expect(
				page.getByRole("button", { name: "Reset to inherited" }),
			).toHaveCount(0);

			await context.close();
		} finally {
			await cleanupHarness(harness);
		}
	});
});

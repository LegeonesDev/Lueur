<?php
// Lance dans Coolify le deploiement du site, puis attend le resultat.
// Execute par scripts/deployer-site.ps1 dans le conteneur de Coolify. ASCII seulement.
require '/var/www/html/vendor/autoload.php';
$laravel = require '/var/www/html/bootstrap/app.php';
$laravel->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

$site = App\Models\Application::where('git_repository', 'LegeonesDev/Lueur')->first();
if (! $site) {
    echo "le projet Lueur est absent de Coolify\n";
    exit(1);
}
$uuid = new_public_id();
$r = queue_application_deployment(application: $site, deployment_uuid: $uuid, no_questions_asked: true);
if (! in_array($r['status'], ['queued', 'success', 'skipped'], true)) {
    echo $r['status'].' : '.($r['message'] ?? '')."\n";
    exit(1);
}
$uuid = $r['deployment_uuid'] ?? $uuid;
for ($i = 0; $i < 300; $i++) {
    $d = App\Models\ApplicationDeploymentQueue::where('deployment_uuid', $uuid)->first();
    if ($d && ! in_array($d->status, ['queued', 'in_progress'], true)) {
        break;
    }
    sleep(2);
}
echo "Coolify : {$d?->status}\n";
if ($d?->status !== 'finished') {
    foreach (array_slice(json_decode($d?->logs ?? '[]', true) ?: [], -15) as $l) {
        echo mb_substr($l['output'] ?? '', 0, 600)."\n";
    }
    exit(1);
}


#include "VideoMode.hpp"
#include "ConfigManager.hpp"
#include "../common/Logger.hpp"
#include <DxLib.h>
#include <algorithm>
#include <windows.h>

namespace VideoMode {

namespace {

	std::weak_ptr<ConfigManager> pending_config;
	bool pending = false;

	Resolution TargetSize(int mode, int width, int height)
	{
		Resolution desktop = DesktopSize();
		if (mode == BORDERLESS) {
			return desktop;
		}
		if (mode == WINDOWED) {
			width = std::min(width, desktop.first);
			height = std::min(height, desktop.second);
		}
		return Resolution(width, height);
	}

	void RebindScreenDepthBuffer()
	{
		const int prev_flag = GetDrawValidGraphCreateZBufferFlag();
		SetDrawValidGraphCreateZBufferFlag(FALSE);
		const int temp_screen = MakeScreen(8, 8, FALSE);
		SetDrawValidGraphCreateZBufferFlag(prev_flag);

		if (temp_screen != -1) {
			SetDrawScreen(temp_screen);
			ClearDrawScreen();
		}
		SetDrawScreen(DX_SCREEN_BACK);
		ClearDrawScreen();
		if (temp_screen != -1) {
			DeleteGraph(temp_screen);
		}
	}

	struct CameraState {
		float near_z, far_z, fov;
		VECTOR position, target, up;
	};

	CameraState SaveCamera()
	{
		CameraState c;
		c.near_z = GetCameraNear();
		c.far_z = GetCameraFar();
		c.fov = GetCameraFov();
		c.position = GetCameraPosition();
		c.target = GetCameraTarget();
		c.up = GetCameraUpVector();
		return c;
	}

	void RestoreCamera(const CameraState& c)
	{
		SetupCamera_Perspective(c.fov);
		SetCameraNearFar(c.near_z, c.far_z);
		SetCameraPositionAndTargetAndUpVec(c.position, c.target, c.up);
	}

}

Resolution DesktopSize()
{
	DEVMODE dm;
	ZeroMemory(&dm, sizeof(dm));
	dm.dmSize = sizeof(dm);
	if (EnumDisplaySettings(nullptr, ENUM_CURRENT_SETTINGS, &dm)) {
		return Resolution(dm.dmPelsWidth, dm.dmPelsHeight);
	}
	return Resolution(GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
}

std::vector<Resolution> AvailableResolutions()
{
	static const int common[][2] = {
		{800, 600}, {1024, 768}, {1280, 720}, {1280, 800}, {1280, 1024},
		{1366, 768}, {1440, 900}, {1600, 900}, {1680, 1050}, {1920, 1080},
		{1920, 1200}, {2560, 1080}, {2560, 1440}, {3440, 1440}, {3840, 2160}
	};

	Resolution desktop = DesktopSize();
	std::vector<Resolution> list;
	for (size_t i = 0; i < sizeof(common) / sizeof(common[0]); ++i) {
		if (common[i][0] <= desktop.first && common[i][1] <= desktop.second) {
			list.push_back(Resolution(common[i][0], common[i][1]));
		}
	}
	if (std::find(list.begin(), list.end(), desktop) == list.end()) {
		list.push_back(desktop);
		std::sort(list.begin(), list.end());
	}
	return list;
}

void SetupBeforeInit(const ConfigManager& config)
{
	const int mode = config.window_mode();
	Resolution size = TargetSize(mode, config.resolution_width(), config.resolution_height());

	ChangeWindowMode(mode == FULLSCREEN ? FALSE : TRUE);
	if (mode == BORDERLESS) {
		SetWindowStyleMode(2);
		SetWindowPosition(0, 0);
	}
	SetGraphMode(size.first, size.second, 32);

	if (config.antialias_samples() > 0) {
		SetFullSceneAntiAliasingMode(config.antialias_samples(), 2);
	}

	SetChangeScreenModeGraphicsSystemResetFlag(FALSE);
}

void RequestApply(const ConfigManagerPtr& config)
{
	pending_config = config;
	pending = true;
}

void ApplyPending()
{
	if (!pending) {
		return;
	}
	pending = false;

	auto config = pending_config.lock();
	if (!config) {
		return;
	}

	const int mode = config->window_mode();
	Resolution size = TargetSize(mode, config->resolution_width(), config->resolution_height());
	Resolution desktop = DesktopSize();

	Logger::Info(_T("Video mode: %d x %d, mode %d"), size.first, size.second, mode);

	const CameraState camera = SaveCamera();

	if (mode == FULLSCREEN) {
		if (GetWindowModeFlag() == TRUE) {
			ChangeWindowMode(FALSE);
		}
		SetGraphMode(size.first, size.second, 32);
	} else {
		SetWindowStyleMode(mode == BORDERLESS ? 2 : 0);
		if (GetWindowModeFlag() == FALSE) {
			ChangeWindowMode(TRUE);
		}
		SetGraphMode(size.first, size.second, 32);
		if (mode == BORDERLESS) {
			SetWindowPosition(0, 0);
		} else {
			SetWindowPosition(std::max(0, (desktop.first - size.first) / 2),
				std::max(0, (desktop.second - size.second) / 2 - 16));
		}
	}

	RebindScreenDepthBuffer();
	RestoreCamera(camera);

	config->SaveOptions();
}

}

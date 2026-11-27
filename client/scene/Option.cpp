//
// Option.cpp
//

#include "Option.hpp"
#include "VideoOption.hpp"
#include "../../common/Logger.hpp"
#include "Dashboard.hpp"
#include "Title.hpp"
#include "../Client.hpp"
#include "../ManagerAccessor.hpp"
#include "../ConfigManager.hpp"
#include "../CommandManager.hpp"
#include "../PlayerManager.hpp"
#include "../AccountManager.hpp"

namespace scene {

const int Option::TAB_BLOCK_HEIGHT = 32;
const int Option::TAB_BLOCK_WIDTH = 128;

int Option::selecting_tab_index;

Option::Option(const ManagerAccessorPtr& manager_accessor,
			const BasePtr& background_scene) :
      manager_accessor_(manager_accessor),
      config_manager_(manager_accessor->config_manager().lock()),
      card_manager_(manager_accessor->card_manager().lock()),
      account_manager_(manager_accessor->account_manager().lock()),
	  background_scene_(background_scene),
      start_count_(0),
	  end_count_(0),
	  exit_flag_(false)
{
    manager_accessor_->set_config_manager(config_manager_);
    manager_accessor_->set_card_manager(card_manager_);
    manager_accessor_->set_account_manager(account_manager_);

    base_image_handle_ = ResourceManager::LoadCachedDivGraph<4>(
            _T("system/images/gui/gui_option_base.png"), 2, 2, 96, 96);

    tab_base_image_handle_ = ResourceManager::LoadCachedDivGraph<3>(
            _T("system/images/gui/gui_option_tab_base.png"), 1, 3, 128, 32);

}

Option::~Option()
{
}

void Option::Begin()
{
	tabs_.push_back(std::make_shared<StatusTab>(manager_accessor_));
	tabs_.push_back(std::make_shared<DisplayTab>(manager_accessor_));
	tabs_.push_back(std::make_shared<VideoTab>(manager_accessor_));
	tabs_.push_back(std::make_shared<InputTab>(manager_accessor_));
	// Enable the Other tab
	// tabs_.push_back(std::make_shared<OtherTab>(manager_accessor_));

	exit_button_.set_width(112);
	exit_button_.set_height(26);
	exit_button_.set_on_click([this]() {
		exit_flag_ = true;
	});
}

void Option::Update()
{
	if (end_count_ > 0) {
		end_count_++;
	} else {
		start_count_++;
	}

	if (background_scene_) {
		background_scene_->Update();
	}

    int screen_width, screen_height;
    GetScreenState(&screen_width, &screen_height, nullptr);

	if (end_count_ > 0) {
		bg_alpha_ = 150 * ((10 - end_count_) / 10.0);
	} else {
		bg_alpha_ = 150 * (start_count_ / 10.0);
	}
	bg_alpha_ = std::min(150, bg_alpha_);

    base_rect_.width = 800;
    base_rect_.height = 480;
    base_rect_.x = (screen_width - base_rect_.width) / 2;

	if (end_count_ > 0) {
		base_rect_.y = -72 - base_rect_.height * (end_count_ / 10.0);
	} else {
		base_rect_.y = -72 - base_rect_.height * ((10 - start_count_) / 10.0);
	}
	base_rect_.y = std::min(-72, base_rect_.y);

	exit_button_.set_left(base_rect_.x + 16);
	exit_button_.set_top(base_rect_.y + base_rect_.height - 72);
	exit_button_.Update();

	tabs_[selecting_tab_index]->set_base_rect(base_rect_);
	tabs_[selecting_tab_index]->Update();
}

void Option::ProcessInput(InputManager* input)
{
	exit_button_.ProcessInput(input);
	if (exit_flag_) {
		exit_flag_ = false;
		if (auto command_manager = manager_accessor_->command_manager().lock()) {
			command_manager->set_client(ClientUniqPtr());
		}
		next_scene_ = std::make_shared<Title>(manager_accessor_);
		return;
	}

    if (end_count_ > 10) {
        next_scene_ = background_scene_;
	} else if(input->GetKeyCount(KEY_INPUT_F2) == 1) {
		next_scene_ = std::make_shared<Dashboard>(manager_accessor_, background_scene_); 
	}

	bool hover = (base_rect_.x <= input->GetMouseX() && input->GetMouseX() <= base_rect_.x + base_rect_.width
        && base_rect_.y <= input->GetMouseY() && input->GetMouseY() <= base_rect_.y + base_rect_.height);

	if (input->GetKeyCount(KEY_INPUT_F1) == 1 ||
		input->GetKeyCount(KEY_INPUT_ESCAPE) == 1 ||
		(!hover && (input->GetMouseLeftCount() == 1 || input->GetMouseRightCount() == 1))) {
		end_count_++;
	}

	int tab_index = 0;
	BOOST_FOREACH(const auto& tab, tabs_) {

		int x = base_rect_.x - 32;
		int y = base_rect_.y;

		int tab_x = x + 64 - 16;
		int tab_y = y + 80 + tab_index * TAB_BLOCK_HEIGHT + TAB_BLOCK_HEIGHT - 8;
		int tab_width = TAB_BLOCK_WIDTH;
		int tab_height = TAB_BLOCK_HEIGHT;

		bool tab_hover = (tab_x <= input->GetMouseX() && input->GetMouseX() <= tab_x + tab_width
			&& tab_y <= input->GetMouseY() && input->GetMouseY() <= tab_y + tab_height);

		if (tab_hover && input->GetMouseLeftCount() == 1) {
			selecting_tab_index = tab_index;
		}

		tab_index++;
	}
	
	tabs_[selecting_tab_index]->ProcessInput(input);

}

void Option::Draw()
{
	if (background_scene_) {
		background_scene_->Draw();
	}

    int screen_width, screen_height;
    GetScreenState(&screen_width, &screen_height, nullptr);
	
	SetDrawBlendMode(DX_BLENDMODE_ALPHA, bg_alpha_);

	DrawBox(0, 0, screen_width, screen_height, GetColor(0, 0, 0), TRUE);
	SetDrawBlendMode(DX_BLENDMODE_NOBLEND, 0);

	int BASE_BLOCK_SIZE = 96;

	int x = base_rect_.x - 32;
	int y = base_rect_.y;
	int width = base_rect_.width + 64;
	int height = base_rect_.height + 32;

    DrawGraph(x, y, *base_image_handle_[0], TRUE);
    DrawGraph(x + width - BASE_BLOCK_SIZE, y, *base_image_handle_[1], TRUE);
    DrawGraph(x, y + height - BASE_BLOCK_SIZE, *base_image_handle_[2], TRUE);
    DrawGraph(x + width - BASE_BLOCK_SIZE, y + height - BASE_BLOCK_SIZE, *base_image_handle_[3], TRUE);

    DrawRectExtendGraphF(x + BASE_BLOCK_SIZE, y,
                         x + width - BASE_BLOCK_SIZE, y + BASE_BLOCK_SIZE,
                         0, 0, 1, BASE_BLOCK_SIZE, *base_image_handle_[1], TRUE);

    DrawRectExtendGraphF(x + BASE_BLOCK_SIZE, y + height - BASE_BLOCK_SIZE,
                         x + width - BASE_BLOCK_SIZE, y + height,
                         0, 0, 1, BASE_BLOCK_SIZE, *base_image_handle_[3], TRUE);

    DrawRectExtendGraphF(x, y + BASE_BLOCK_SIZE,
                         x + BASE_BLOCK_SIZE, y + height - BASE_BLOCK_SIZE,
                         0, 0, BASE_BLOCK_SIZE, 1, *base_image_handle_[2], TRUE);

    DrawRectExtendGraphF(x + width - BASE_BLOCK_SIZE, y + BASE_BLOCK_SIZE,
                         x + width, y + height - BASE_BLOCK_SIZE,
                         0, 0, BASE_BLOCK_SIZE, 1, *base_image_handle_[3], TRUE);

    DrawRectExtendGraphF(x + BASE_BLOCK_SIZE, y + BASE_BLOCK_SIZE,
                         x + width - BASE_BLOCK_SIZE, y + height - BASE_BLOCK_SIZE,
                         0, 0, 1, 1, *base_image_handle_[3], TRUE);

	
	DrawGraph(x + 64 - 16, y + 80 - 8, *tab_base_image_handle_[0], TRUE);
	DrawGraph(x + 64 - 16, y + height - 80 - 8, *tab_base_image_handle_[2], TRUE);

	int tab_index = 0;
	BOOST_FOREACH(const auto& tab, tabs_) {

		int tab_x = x + 64;
		int tab_y = y + 80 + tab_index * TAB_BLOCK_HEIGHT + TAB_BLOCK_HEIGHT;

		if (selecting_tab_index == tab_index) {

			DrawRectExtendGraphF(tab_x - 16, y + 80 - 8 + TAB_BLOCK_HEIGHT,
								 tab_x - 16 + TAB_BLOCK_WIDTH, tab_y - 8,
								 0, TAB_BLOCK_HEIGHT - 1, TAB_BLOCK_WIDTH, 1,
								 *tab_base_image_handle_[0], TRUE);

			DrawGraph(tab_x - 16, tab_y - 8, *tab_base_image_handle_[1], TRUE);

			DrawRectExtendGraphF(tab_x - 16, tab_y - 8 + TAB_BLOCK_HEIGHT,
								 tab_x - 16 + TAB_BLOCK_WIDTH, y + height - 80 - 8,
								 0, 0, TAB_BLOCK_WIDTH, 1, *tab_base_image_handle_[2], TRUE);

		} else {
			SetDrawBlendMode(DX_BLENDMODE_ALPHA, 150);
		}

		DrawStringToHandle(tab_x, tab_y, tab->name().c_str(),
			GetColor(0, 0, 0), ResourceManager::default_font_handle());

		SetDrawBlendMode(DX_BLENDMODE_NOBLEND, 0);

		tab_index++;
	}

	tabs_[selecting_tab_index]->Draw();

	exit_button_.Draw();
	const TCHAR* exit_text = _LT("option.exit_server");
	if (exit_text[0] == _T('[')) {
		exit_text = _T("Exit Server");
	}
	int exit_text_width = GetDrawStringWidthToHandle(exit_text, _tcslen(exit_text), ResourceManager::default_font_handle());
	DrawStringToHandle(exit_button_.left() + (exit_button_.width() - exit_text_width) / 2,
		exit_button_.top() + (exit_button_.height() - 18) / 2,
		exit_text, GetColor(0, 0, 0), ResourceManager::default_font_handle());
}

void Option::End()
{

}

OptionTabBase::OptionTabBase(const tstring name, const ManagerAccessorPtr& manager_accessor) :
	name_(name),
	manager_accessor_(manager_accessor)
{

}

tstring OptionTabBase::name() const
{
	return name_;
}

void OptionTabBase::set_base_rect(const Rect& rect)
{
	base_rect_ = rect;
}

void OptionTabBase::Update()
{
	int left = base_rect_.x + 128 + 64;
	int top = base_rect_.y + 80 + 32;

	BOOST_FOREACH(const auto& item, items_) {
		item->set_base_rect(Rect(left, top));
		top += item->height();
	}
}

void OptionTabBase::ProcessInput(InputManager* input)
{
	BOOST_FOREACH(const auto& item, items_) {
		item->ProcessInput(input);
	}
}

void OptionTabBase::Draw()
{
	BOOST_FOREACH(const auto& item, items_) {
		item->Draw();
	}
}

// Status tab

StatusTab::StatusTab(const ManagerAccessorPtr& manager_accessor) :
	OptionTabBase(_LT("option.status.name"), manager_accessor)
{
	auto account_manager = manager_accessor_->account_manager().lock();
	auto command_manager = manager_accessor_->command_manager().lock();
	auto player_manager = manager_accessor_->player_manager().lock();

	items_.push_back(std::make_shared<TextItem>(_LT("option.status.nickname"),
		std::make_shared<std::function<tstring(void)>>(
		[account_manager](){
			return unicode::ToTString(account_manager->name());
		}), manager_accessor_));

	items_.push_back(std::make_shared<TextItem>(_LT("option.status.trip"),
		std::make_shared<std::function<tstring(void)>>(
		[player_manager](){
			return unicode::ToTString(player_manager->GetMyself()->trip());
		}), manager_accessor_));

	items_.push_back(std::make_shared<TextItem>(_LT("option.status.modelname"),
		std::make_shared<std::function<tstring(void)>>(
		[account_manager](){
			return unicode::ToTString(account_manager->model_name());
		}), manager_accessor_));

	items_.push_back(std::make_shared<TextItem>(_LT("option.status.channel"),
		std::make_shared<std::function<tstring(void)>>(
		[player_manager, command_manager]() -> tstring {
			auto channel = player_manager->GetMyself()->channel();
			auto name = command_manager->channels().at(channel)->name;
			return (tformat(_T("%s (%d)")) % unicode::ToTString(name) % static_cast<int>(channel)).str();
		}), manager_accessor_));

	items_.push_back(std::make_shared<TextItem>(_LT("option.status.user_id"),
		std::make_shared<std::function<tstring(void)>>(
		[command_manager](){
			return (tformat(_T("%d")) % command_manager->user_id()).str();
		}), manager_accessor_));

	items_.push_back(std::make_shared<TextItem>(_LT("option.status.stage"),
		std::make_shared<std::function<tstring(void)>>(
		[player_manager, command_manager]() -> tstring {
			auto channel = player_manager->GetMyself()->channel();
			auto stage = command_manager->channels().at(channel)->stage;
			return unicode::ToTString(stage);
		}), manager_accessor_));

	items_.push_back(std::make_shared<TextItem>(_LT("option.status.position"),
		std::make_shared<std::function<tstring(void)>>(
		[player_manager]() -> tstring {
			const auto& pos = player_manager->GetMyself()->position();
			return (tformat(_T("X: %d     Y: %d     Z: %d")) % pos.x % pos.y % pos.z).str();
		}), manager_accessor_));

	items_.push_back(std::make_shared<TextItem>(_LT("option.status.receive_average"),
		std::make_shared<std::function<tstring(void)>>(
		[command_manager]() -> tstring {
			return (tformat(_T("%.1lf byte/s")) % command_manager->GetReadByteAverage()).str();
		}), manager_accessor_));

	items_.push_back(std::make_shared<TextItem>(_LT("option.status.send_average"),
		std::make_shared<std::function<tstring(void)>>(
		[command_manager]() -> tstring {
			return (tformat(_T("%.1lf byte/s")) % command_manager->GetWriteByteAverage()).str();
		}), manager_accessor_));
}


// Display tab

DisplayTab::DisplayTab(const ManagerAccessorPtr& manager_accessor) :
	OptionTabBase(_LT("option.display.name"), manager_accessor)
{
	items_.push_back(std::make_shared<RadioButtonItem>(
		_LT("option.display.show_nametag"),
		_LT("option.display.show_nametag_json"),
		std::make_shared<RadioButtonItemGetter>(
		[manager_accessor]() -> int{
			auto config_manager = 
				manager_accessor->config_manager().lock();
			return config_manager->show_nametag();
		}),
		std::make_shared<RadioButtonItemSetter>(
		[manager_accessor](int value){
			if (auto config_manager = 
				manager_accessor->config_manager().lock()) {
				return config_manager->set_show_nametag(value);
			}
		}),
		manager_accessor_));


	items_.push_back(std::make_shared<RadioButtonItem>(
		_LT("option.display.show_modelname"),
		_LT("option.display.show_modelname_json"),
		std::make_shared<RadioButtonItemGetter>(
		[manager_accessor]() -> int{
			auto config_manager = 
				manager_accessor->config_manager().lock();
			return config_manager->show_modelname();
		}),
		std::make_shared<RadioButtonItemSetter>(
		[manager_accessor](int value){
			if (auto config_manager = 
				manager_accessor->config_manager().lock()) {
				return config_manager->set_show_modelname(value);
			}
		}),
		manager_accessor_));
}

// Input tab

InputTab::InputTab(const ManagerAccessorPtr& manager_accessor) :
	OptionTabBase(_LT("option.input.name"), manager_accessor)
{
	items_.push_back(std::make_shared<RadioButtonItem>(
		_LT("option.input.gamepad_type"),
		_LT("option.input.gamepad_type_json"),
		std::make_shared<RadioButtonItemGetter>(
		[manager_accessor]() -> int{
			auto config_manager = 
				manager_accessor->config_manager().lock();
			return config_manager->gamepad_type();
		}),
		std::make_shared<RadioButtonItemSetter>(
		[manager_accessor](int value){
			if (auto config_manager = 
				manager_accessor->config_manager().lock()) {
				InputManager::SetGamepadType(value);
				config_manager->set_gamepad_type(value);
			}
		}),
		manager_accessor_));

		// Added the ability to enable gamepad only when game is active
		items_.push_back(std::make_shared<RadioButtonItem>(
		_LT("option.input.gamepad_enable"),
		_LT("option.input.gamepad_enable_json"),
		std::make_shared<RadioButtonItemGetter>(
		[manager_accessor]() -> int{
			auto config_manager = 
				manager_accessor->config_manager().lock();
			return config_manager->gamepad_enable();
		}),
		std::make_shared<RadioButtonItemSetter>(
		[manager_accessor](int value){
			if (auto config_manager = 
				manager_accessor->config_manager().lock()) {
				InputManager::SetGamepadEnable(value);
				config_manager->set_gamepad_enable(value);
			}
		}),
		manager_accessor_));

		// Added the ability to change gamepad buttons
		items_.push_back(std::make_shared<RadioButtonItem>(
		_LT("option.input.gamepad_jump"),
		_LT("option.input.gamepad_jump_json"),
		std::make_shared<RadioButtonItemGetter>(
		[manager_accessor]() -> int{
			auto config_manager = 
				manager_accessor->config_manager().lock();
			return config_manager->gamepad_jump();
		}),
		std::make_shared<RadioButtonItemSetter>(
		[manager_accessor](int value){
			if (auto config_manager = 
				manager_accessor->config_manager().lock()) {
				InputManager::SetGamepadJump(value);
				config_manager->set_gamepad_jump(value);
			}
		}),
		manager_accessor_));

		items_.push_back(std::make_shared<RadioButtonItem>(
		_LT("option.input.gamepad_speed"),
		_LT("option.input.gamepad_speed_json"),
		std::make_shared<RadioButtonItemGetter>(
		[manager_accessor]() -> int{
			auto config_manager = 
				manager_accessor->config_manager().lock();
			return config_manager->gamepad_speed();
		}),
		std::make_shared<RadioButtonItemSetter>(
		[manager_accessor](int value){
			if (auto config_manager = 
				manager_accessor->config_manager().lock()) {
				InputManager::SetGamepadSpeed(value);
				config_manager->set_gamepad_speed(value);
			}
		}),
		manager_accessor_));

		items_.push_back(std::make_shared<RadioButtonItem>(
		_LT("option.input.gamepad_warp"),
		_LT("option.input.gamepad_warp_json"),
		std::make_shared<RadioButtonItemGetter>(
		[manager_accessor]() -> int{
			auto config_manager = 
				manager_accessor->config_manager().lock();
			return config_manager->gamepad_warp();
		}),
		std::make_shared<RadioButtonItemSetter>(
		[manager_accessor](int value){
			if (auto config_manager = 
				manager_accessor->config_manager().lock()) {
				InputManager::SetGamepadWarp(value);
				config_manager->set_gamepad_warp(value);
			}
		}),
		manager_accessor_));

		items_.push_back(std::make_shared<RadioButtonItem>(
		_LT("option.input.gamepad_sshot"),
		_LT("option.input.gamepad_sshot_json"),
		std::make_shared<RadioButtonItemGetter>(
		[manager_accessor]() -> int{
			auto config_manager = 
				manager_accessor->config_manager().lock();
			return config_manager->gamepad_sshot();
		}),
		std::make_shared<RadioButtonItemSetter>(
		[manager_accessor](int value){
			if (auto config_manager = 
				manager_accessor->config_manager().lock()) {
				InputManager::SetGamepadSShot(value);
				config_manager->set_gamepad_sshot(value);
			}
		}),
		manager_accessor_));
		// Added the ability to change movement speed type
		items_.push_back(std::make_shared<RadioButtonItem>(
		_LT("option.input.walk_change_type"),
		_LT("option.input.walk_change_type_json"),
		std::make_shared<RadioButtonItemGetter>(
		[manager_accessor]() -> int{
			auto config_manager = 
				manager_accessor->config_manager().lock();
			return config_manager->walk_change_type();
		}),
		std::make_shared<RadioButtonItemSetter>(
		[manager_accessor](int value){
			if (auto config_manager = 
				manager_accessor->config_manager().lock()) {
				InputManager::SetGamepadSShot(value);
				config_manager->set_walk_change_type(value);
			}
		}),
		manager_accessor_));
		items_.push_back(std::make_shared<RadioButtonItem>(
		_LT("option.input.camera_direction"),
		_LT("option.input.camera_direction_json"),
		std::make_shared<RadioButtonItemGetter>(
		[manager_accessor]() -> int{
			auto config_manager = 
				manager_accessor->config_manager().lock();
			return config_manager->camera_direction();
		}),
		std::make_shared<RadioButtonItemSetter>(
		[manager_accessor](int value){
			if (auto config_manager = 
				manager_accessor->config_manager().lock()) {
				InputManager::SetGamepadType(value);
				config_manager->set_camera_direction(value);
			}
		}),
		manager_accessor_));
}

// Other tab

OtherTab::OtherTab(const ManagerAccessorPtr& manager_accessor) :
	OptionTabBase(_LT("option.others.name"), manager_accessor)
{
	/*
	items_.push_back(std::make_shared<RadioButtonItem>(
		// This means "Integration with Bouyomi-chan"
		_T("棒読みちゃんと連携"),
		// Off: 0, On: 1
		_T("{\"オフ\":0,\"オン\":1}"),
		std::make_shared<RadioButtonItemGetter>(
		[manager_accessor]() -> int{
			auto config_manager = 
				manager_accessor->config_manager().lock();
			return config_manager->bouyomi_chan();
		}),
		std::make_shared<RadioButtonItemSetter>(
		[manager_accessor](int value){
			if (auto config_manager = 
				manager_accessor->config_manager().lock()) {
				return config_manager->set_bouyomi_chan(value);
			}
		}),
		manager_accessor_));
	*/
	
	// Add the option to change how characters are loaded
	items_.push_back(std::make_shared<RadioButtonItem>(
		_LT("option.others.modelload_mode"),
		_LT("option.others.modelload_mode_json"),
		std::make_shared<RadioButtonItemGetter>(
		[manager_accessor]() -> int{
			auto config_manager = 
				manager_accessor->config_manager().lock();
			return config_manager->modelload_mode();
		}),
		std::make_shared<RadioButtonItemSetter>(
		[manager_accessor](int value){
			if (auto config_manager = 
				manager_accessor->config_manager().lock()) {
				return config_manager->set_modelload_mode(value);
			}
		}),
		manager_accessor_));
}

OptionItemBase::OptionItemBase(const ManagerAccessorPtr& manager_accessor) :
	manager_accessor_(manager_accessor)
{

}

void OptionItemBase::set_base_rect(const Rect& rect)
{
	base_rect_ = rect;
}

TextItem::TextItem(const tstring& name,
	const TextItemCallbackPtr& callback,
	const ManagerAccessorPtr& manager_accessor) :
		OptionItemBase(manager_accessor),
		name_(name),
		callback_(callback)
{

}

void TextItem::Update()
{

}

void TextItem::ProcessInput(InputManager* input)
{

}

void TextItem::Draw()
{
	DrawStringToHandle(base_rect_.x, base_rect_.y,
		name_.c_str(), GetColor(58, 133, 86), ResourceManager::default_font_handle());

	if (callback_) {
		DrawStringToHandle(base_rect_.x + 192, base_rect_.y,
			(*callback_)().c_str(),
			GetColor(0, 0, 0), ResourceManager::default_font_handle());
	}
}

int TextItem::height() const
{
	return 24;
}


DescriptionItem::DescriptionItem(const tstring& text,
	const ManagerAccessorPtr& manager_accessor) :
		OptionItemBase(manager_accessor),
		text_(text)
{

}

void DescriptionItem::Update()
{

}

void DescriptionItem::ProcessInput(InputManager* input)
{

}

void DescriptionItem::Draw()
{
	DrawStringToHandle(base_rect_.x + 192, base_rect_.y,
		text_.c_str(),
		GetColor(180, 180, 180), ResourceManager::default_font_handle());
}

int DescriptionItem::height() const
{
	return 24;
}


RadioButtonItem::RadioButtonItem(const tstring& name,
	const tstring& items,
	const RadioButtonItemGetterPtr& getter,
	const RadioButtonItemSetterPtr& setter,
	const ManagerAccessorPtr& manager_accessor) :
		OptionItemBase(manager_accessor),
		name_(name),
		getter_(getter),
		setter_(setter),
		selecting_index_(0)
{
	// Button text wasn't displaying correctly because of limited characters, so the image was divided into 4 parts instead of 3
	// selecting_bg_image_handle_ = ResourceManager::LoadCachedDivGraph<3>(
			// _T("system/images/gui/gui_option_selecting_bg.png"), 3, 1, 16, 24);　
    selecting_bg_image_handle_ = ResourceManager::LoadCachedDivGraph<4>(
            _T("system/images/gui/gui_option_selecting_bg.png"), 4, 1, 12, 24);

	ptree item_array;
	try {
		read_json(std::stringstream(unicode::ToString(items)), item_array);
	} catch (const std::exception& e) {
		Logger::Error(_T("Invalid option choices %s: %s"), items, unicode::ToTString(e.what()));
	}

	int index = 0;
	BOOST_FOREACH(const auto& item, item_array) {
		auto text = unicode::ToTString(item.first);
		int width = GetDrawStringWidthToHandle(
			text.c_str(), text.size(), ResourceManager::default_font_handle());
		items_.push_back(Item(text, item.second.get_value<int>(), width));

		index++;
	}
}

void RadioButtonItem::Update()
{

}

void RadioButtonItem::ProcessInput(InputManager* input)
{
	int item_left = base_rect_.x + 192;
	int index = 0;
	BOOST_FOREACH(auto& item, items_) {
		int left = item_left;
		int right = left + item.width;

		item.hover = (left <= input->GetMouseX() && input->GetMouseX() <= right
			&& base_rect_.y <= input->GetMouseY() && input->GetMouseY() <= base_rect_.y + height());

		if (item.hover && input->GetMouseLeftCount() == 1) {
			(*setter_)(item.value);
		}
		// Modified so when a button is pressed in the options screen, the corresponding button is identified
		// Since there is no clear identification method, options with 13 choices are treated as controller button selections

		if (!item.hover) {
			int botton_mask = ( item.value  == 0 ? 0 : 0x08 << item.value);
			item.hover = (items_.size() == 13 && input->GetGamepadCount(botton_mask) > 0);
		}
		item_left += item.width + 20;
		index++;
	}
}

void RadioButtonItem::Draw()
{
	DrawStringToHandle(base_rect_.x, base_rect_.y,
		name_.c_str(), GetColor(58, 133, 86), ResourceManager::default_font_handle());

	int item_left = base_rect_.x + 192;
	int value = (*getter_)();
	int index = 0;
	BOOST_FOREACH(const auto& item, items_) {

		int left = item_left;
		int right = left + item.width;

		if (value != item.value) {
			if (item.hover) {
				SetDrawBlendMode(DX_BLENDMODE_ALPHA, 100);
			} else {
				SetDrawBlendMode(DX_BLENDMODE_SUB, 40);
			}
		}
		DrawGraph(left - 8, base_rect_.y - 4, *selecting_bg_image_handle_[0], TRUE);
		// Button text wasn't displaying correctly because of limited characters, so the image was divided into 4 parts instead of 3
		/*
		DrawRectExtendGraphF(left - 8 + 16, base_rect_.y - 4,
								right - 16 + 8, base_rect_.y + 20,
								0, 0, 1, 24, *selecting_bg_image_handle_[2], TRUE);
		DrawGraph(right - 16 + 8, base_rect_.y - 4, *selecting_bg_image_handle_[2], TRUE);
		*/
		DrawRectExtendGraphF(left - 8 + 12, base_rect_.y - 4,
								right - 12 + 8, base_rect_.y + 20,
								0, 0, 1, 24, *selecting_bg_image_handle_[2], TRUE);
		DrawGraph(right - 16 + 12, base_rect_.y - 4, *selecting_bg_image_handle_[3], TRUE);
		SetDrawBlendMode(DX_BLENDMODE_NOBLEND, 4);

		DrawStringToHandle(left, base_rect_.y,
			item.name.c_str(),
			GetColor(0, 0, 0), ResourceManager::default_font_handle());
		

		item_left += item.width + 20;

		index++;
	}
}

int RadioButtonItem::height() const
{
	return 24;
}

}
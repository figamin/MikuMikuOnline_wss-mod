//
// MainLoop.cpp
//

#include "MainLoop.hpp"
#include "Option.hpp"
#include "Dashboard.hpp"
#include "ChannelChange.hpp"
#include <vector>
#include <algorithm>
#include "../PlayerManager.hpp"
#include "../CardManager.hpp"
#include "../CommandManager.hpp"
#include "../WorldManager.hpp"
#include "../AccountManager.hpp"
#include "../ConfigManager.hpp"
#include "../ResourceManager.hpp"
#include "../WindowManager.hpp"
#include "../SocketServerManager.hpp"
#include "../Core.hpp"
#include <shlwapi.h>
#include "ServerChange.hpp"
#include "../Music.hpp"
// Added to display a message when taking a screenshot
#include "../../common/unicode.hpp"

namespace scene {

MainLoop::MainLoop(const ManagerAccessorPtr& manager_accessor) :
      manager_accessor_(manager_accessor),
      player_manager_(manager_accessor->player_manager().lock()),
      card_manager_(manager_accessor->card_manager().lock()),
      command_manager_(manager_accessor->command_manager().lock()),
      world_manager_(manager_accessor->world_manager().lock()),
      account_manager_(manager_accessor->account_manager().lock()),
      config_manager_(manager_accessor->config_manager().lock()),
      window_manager_(std::make_shared<WindowManager>(manager_accessor_)),
      socket_server_manager_(std::make_shared<SocketServerManager>(manager_accessor_)),
      inputbox_(std::make_shared<InputBox>(manager_accessor_)),
      minimap_(std::make_shared<MiniMap>(manager_accessor)),
      snapshot_number_(0),
      snapshot_(false)
{
    manager_accessor_->set_window_manager(window_manager_);

    inputbox_->ReloadTabs();
    inputbox_->Activate();
    card_manager_->AddNativeCard("inputbox", inputbox_);

    minimap_->UIPlacement(config_manager_->screen_width() - MINIMAP_MINSIZE - 12, 12);
    card_manager_->AddNativeCard("radar", minimap_);

    window_manager_->RestorePosition();

    socket_server_manager_->Start();
}

MainLoop::~MainLoop()
{
    window_manager_->SavePosition();
    account_manager_->Save("./user/account.xml");
}

void MainLoop::Begin()
{
    // Nothing changed
}

void MainLoop::Update()
{
    if (auto window_manager = manager_accessor_->window_manager().lock()) {
        window_manager->Update();
    }
    command_manager_->Update();
    player_manager_->Update();
    card_manager_->Update();
    world_manager_->Update();
    ResourceManager::music()->Update();

    static int cleanup_counter = 0;
    if (cleanup_counter % (60 * 30) == 0) {
        ResourceManager::ClearModelHandle();
    }
    cleanup_counter++;
}

void MainLoop::DrawPlayerList()
{
    int screen_width, screen_height;
    GetScreenState(&screen_width, &screen_height, nullptr);
    const int font = ResourceManager::default_font_handle();

    const int hud_teal = GetColor(133, 211, 192);
    const int hud_text = GetColor(34, 34, 34);
    const int header_text = GetColor(255, 255, 255);
    const int row_yellow = GetColor(238, 238, 175);
    const int row_white = GetColor(255, 255, 255);

    SetDrawBlendMode(DX_BLENDMODE_ALPHA, 140);
    DrawBox(0, 0, screen_width, screen_height, GetColor(0, 0, 0), TRUE);
    SetDrawBlendMode(DX_BLENDMODE_NOBLEND, 0);

    auto players = player_manager_->GetAll();
    std::sort(players.begin(), players.end(), [](const PlayerPtr& a, const PlayerPtr& b) {
        return a->name() < b->name();
    });
    const auto myself = player_manager_->GetMyself();

    const int block = 24;           // board corner size, as in UIBoard
    const int inset = 12;           // content inset, as in the radar
    const int row_height = 18;
    const int header_height = 20;
    const int width = std::min(420, screen_width - 40);
    const int max_rows = std::max(1, (screen_height - 80 - header_height - inset * 2) / row_height - 1);
    const int rows = std::min(static_cast<int>(players.size()), max_rows);
    const bool overflow = rows < static_cast<int>(players.size());
    const int height = inset * 2 + header_height + 4 + (rows + (overflow ? 1 : 0)) * row_height;
    const int x = (screen_width - width) / 2;
    const int y = std::max(20, (screen_height - height) / 2);

    static std::array<ImageHandlePtr, 4> board;
    if (!board[0]) {
        board = ResourceManager::LoadCachedDivGraph<4>(_T("system/images/gui/gui_board_bg.png"), 2, 2, 24, 24);
    }
    SetDrawBlendMode(DX_BLENDMODE_ADD, 255);
    DrawGraph(x, y, *board[0], TRUE);
    DrawGraph(x + width - block, y, *board[1], TRUE);
    DrawGraph(x, y + height - block, *board[2], TRUE);
    DrawTurnGraph(x + width - block, y + height - block, *board[2], TRUE);
    DrawRectExtendGraphF(x + block, y, x + width - block, y + block, 0, 0, 1, block, *board[1], TRUE);
    DrawRectExtendGraphF(x + block, y + height - block, x + width - block, y + height, 0, 0, 1, block, *board[3], TRUE);
    DrawRectExtendGraphF(x, y + block, x + block, y + height - block, 0, 0, block, 1, *board[2], TRUE);
    DrawRectExtendGraphF(x + width - block, y + block, x + width, y + height - block, 0, 0, block, 1, *board[3], TRUE);
    DrawRectExtendGraphF(x + block, y + block, x + width - block, y + height - block, 0, 0, 1, 1, *board[3], TRUE);
    SetDrawBlendMode(DX_BLENDMODE_NOBLEND, 0);

    const int left = x + inset;
    const int right = x + width - inset;
    const int text_pad = 4;

    const tstring title = (tformat(_T("Players (%d)")) % players.size()).str();
    DrawStringToHandle(left + text_pad, y + inset + 1, title.c_str(), header_text, font);
    const TCHAR* ping_header = _T("Ping");
    DrawStringToHandle(right - text_pad - GetDrawStringWidthToHandle(ping_header, _tcslen(ping_header), font),
        y + inset + 1, ping_header, header_text, font);

    const int rows_top = y + inset + header_height + 4;
    for (int i = 0; i < rows; ++i) {
        const auto& player = players[i];
        const int row_y = rows_top + i * row_height;
        const bool is_me = myself && player->id() == myself->id();

        SetDrawBlendMode(DX_BLENDMODE_ALPHA, 204);
        DrawBox(left, row_y, right, row_y + row_height,
            is_me ? hud_teal : (i % 2 == 0 ? row_yellow : row_white), TRUE);
        SetDrawBlendMode(DX_BLENDMODE_NOBLEND, 0);

        tstring name = unicode::ToTString(player->name());
        if (name.empty()) {
            name = _T("(no name)");
        }
        DrawStringToHandle(left + text_pad, row_y + 1, name.c_str(), hud_text, font);

        const int ping = player->ping();
        const tstring ping_text = ping < 0 ? tstring(_T("-")) : (tformat(_T("%d ms")) % ping).str();
        const int ping_color = ping < 0 ? GetColor(110, 110, 110)
            : ping < 80 ? GetColor(30, 130, 60)
            : ping < 150 ? GetColor(170, 120, 0)
            : GetColor(190, 40, 40);
        DrawStringToHandle(right - text_pad - GetDrawStringWidthToHandle(ping_text.c_str(), ping_text.size(), font),
            row_y + 1, ping_text.c_str(), ping_color, font);
    }

    if (overflow) {
        const tstring more = (tformat(_T("and %d more")) % (players.size() - rows)).str();
        DrawStringToHandle(left + text_pad, rows_top + rows * row_height + 1, more.c_str(), hud_text, font);
    }
}

void MainLoop::ProcessInput(InputManager* input)
{
    show_player_list_ = input->GetKeyCount(KEY_INPUT_TAB) > 0;

    if(world_manager_->stage()->host_change_flag())
    {
        next_scene_ = std::make_shared<scene::ServerChange>(manager_accessor_);
    } 
    else if (input->GetKeyCount(KEY_INPUT_F1) == 1) {
        inputbox_->Inactivate();
        next_scene_ = std::make_shared<scene::Option>(manager_accessor_, shared_from_this());
    } 
    else if (input->GetKeyCount(KEY_INPUT_F2) == 1) {
        inputbox_->Inactivate();
        next_scene_ = std::make_shared<scene::Dashboard>(manager_accessor_, shared_from_this());
    }

    if (auto window_manager = manager_accessor_->window_manager().lock()) {
        window_manager->ProcessInput(input);
    }
    player_manager_->ProcessInput(input);
    card_manager_->ProcessInput(input);
    world_manager_->ProcessInput(input);

    if((input->GetKeyCount(InputManager::KEYBIND_SCREEN_SHOT) == 1 && GetActiveFlag() != 0) ||
       input->GetGamepadCount(InputManager::PADBIND_SCREEN_SHOT) == 1)
    {
        snapshot_ = true;
    }

    if (const auto& channel = command_manager_->current_channel()) {
        BOOST_FOREACH(const auto& warp_point, channel->warp_points) {
            auto point = warp_point.position;
            point.y += 30;
            const auto& pos = player_manager_->GetMyself()->position();

            auto distance = VSize(warp_point.position - VGet(pos.x, pos.y, pos.z));
            if (distance < 50 && ((input->GetKeyCount(KEY_INPUT_M) == 1 && GetActiveFlag() != 0) ||
                input->GetGamepadCount(InputManager::PADBIND_WARP) == 1)) {

                if (player_manager_->GetMyself()->channel() == warp_point.channel) {
                    if (warp_point.destination) {
                        world_manager_->myself()->ResetPosition(warp_point.destination);
                    }
                } else {
                    next_scene_ = std::make_shared<scene::ChannelChange>(
                        warp_point.channel,
                        warp_point.destination,
                        manager_accessor_);
                }
            }
        }
    }
}

void MainLoop::Draw()
{
    world_manager_->Draw();
    player_manager_->Draw();
    card_manager_->Draw();
    if (auto window_manager = manager_accessor_->window_manager().lock()) {
        window_manager->Draw();
    }

    if (show_player_list_) {
        DrawPlayerList();
    }

    if (snapshot_) {
        using namespace boost::filesystem;
        if (!exists("./screenshot")) {
            create_directory("./screenshot");
        }
        TCHAR tmp_str[MAX_PATH];
        _stprintf(tmp_str, _T(".\\screenshot\\ss%03d.png"), snapshot_number_);
        while(PathFileExists(tmp_str)) {
            snapshot_number_++;
            _stprintf(tmp_str, _T(".\\screenshot\\ss%03d.png"), snapshot_number_);
        }
        SaveDrawScreenToPNG(0, 0, config_manager_->screen_width(), config_manager_->screen_height(), tmp_str);

        boost::posix_time::ptime now = boost::posix_time::second_clock::universal_time();
        auto time_string = to_iso_extended_string(now);
        std::string info_json;
        auto id = player_manager_->GetMyself()->id();
        info_json += "{";
        info_json += (boost::format("\"id\":\"%d\",") % id).str();
        info_json += (boost::format("\"time\":\"%s\"") % time_string).str();
        info_json += "}";
        _stprintf(tmp_str, _T("{\"private\":[%d,%d],\"body\":\"Screenshot saved: %03d.png\"}"), id, id, snapshot_number_);
        card_manager_->OnReceiveJSON(info_json, unicode::ToString(tmp_str));
        snapshot_number_++;
        snapshot_ = false;
    }

    if (const auto& channel = command_manager_->current_channel()) {
        BOOST_FOREACH(const auto& warp_point, channel->warp_points) {
            auto point = warp_point.position;
            point.y += 30;
            const auto& pos = player_manager_->GetMyself()->position();
            auto distance = VSize(warp_point.position - VGet(pos.x, pos.y, pos.z));

            if (world_manager_->stage()->IsVisiblePoint(point)) {
                auto screen_pos = ConvWorldPosToScreenPos(point);
                int x = static_cast<int>(screen_pos.x / 2) * 2;
                int y = static_cast<int>(screen_pos.y / 2) * 2 - 16;

                UILabel label_;
                label_.set_width(160);
                auto text = unicode::ToTString(warp_point.name);
                if (distance < 50) {
                    text += _T("\nPress M to warp!");
                    label_.set_bgcolor(UIBase::Color(0,0,0,150));
                } else {
                    label_.set_bgcolor(UIBase::Color(0,0,0,150));
                }
                label_.set_text(text);
                label_.set_textcolor(UIBase::Color(255,255,255,255));

                label_.set_left(x - 60);
                label_.set_top(y + 10);

                label_.Update();
                label_.Draw();
            }
        }
    }

    if (command_manager_->status() == CommandManager::STATUS_ERROR){
        SetDrawBlendMode(DX_BLENDMODE_MUL, 120);
        DrawBox(0,0,config_manager_->screen_width(),config_manager_->screen_height(),GetColor(0,0,0),1);
        SetDrawBlendMode(DX_BLENDMODE_NOBLEND, 0);
        auto str = unicode::ToTString(_T("Disconnected from the server."));
        auto width = GetDrawStringWidthToHandle(str.c_str(),str.length(),ResourceManager::default_font_handle());
        DrawStringToHandle(
            config_manager_->screen_width() / 2 - width,
            config_manager_->screen_height() / 2 - ResourceManager::default_font_size(),
            str.c_str(), GetColor(255,255,255), ResourceManager::default_font_handle());
        SetDrawBlendMode(DX_BLENDMODE_NOBLEND, 0);
    }
}

void MainLoop::End()
{
    next_scene_ = BasePtr();
}

} // namespace scene
